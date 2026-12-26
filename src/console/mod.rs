mod commands;
mod prompt;
mod style;

use crate::app::{App, Event, Supply};
use crate::config::own_addresses;
use crate::data::master::Master;
use crate::emulator::Link;
use crate::rules::gacha;
use anyhow::{Context, Error, Result};
use commands::Reply;
use prompt::{PROMPT, Prompt};
use rustyline::error::ReadlineError;
use rustyline::history::DefaultHistory;
use rustyline::{CompletionType, Config, Editor, ExternalPrinter};
use std::io::IsTerminal;
use std::sync::Arc;
use style::{BAD, FAINT, GOOD, NAME, TITLE, number, paint, plural};
use time::OffsetDateTime;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::runtime::Handle;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::oneshot;

const NO_ADB: &str = "adb was not found, check [emulator] in config.toml";

pub fn fatal(error: &Error) {
    anstream::eprintln!("\n  {} {error:#}\n", paint(BAD, "Could not start:"));
}

fn contents(m: &Master) -> String {
    let banners = gacha::open_banners(m, OffsetDateTime::now_utc());
    format!(
        "{}, {}, {}",
        plural(m.playable().count(), "character"),
        plural(m.usable_gear().count(), "equip"),
        plural(banners, "open banner"),
    )
}

fn friends(app: &App) -> Option<String> {
    if app.config.server.bind.is_loopback() {
        return None;
    }
    let addresses = match app.config.friends.address {
        Some(address) => vec![address],
        None => own_addresses(),
    };
    let list: Vec<String> = addresses.iter().map(|a| paint(NAME, a)).collect();
    Some(match list.as_slice() {
        [] => "can join with the address of this computer".into(),
        [one] => format!("can join with {one}"),
        _ => format!("can join with one of {}", list.join(", ")),
    })
}

fn row(label: &str, text: String) -> String {
    format!("  {}{text}", paint(FAINT, format!("{label:<11}")))
}

fn title() -> String {
    format!(
        "  {} {}",
        paint(TITLE, "ChronoDBL"),
        paint(FAINT, env!("CARGO_PKG_VERSION"))
    )
}

fn banner(app: &App) -> String {
    let master = app.master();
    let state = app.lock();
    let player = state
        .current()
        .map_or("new, created when you open the game".into(), |p| {
            format!("{}: {}", paint(NAME, &p.name), commands::summary(p))
        });
    let data = if master.is_ready() {
        contents(&master)
    } else {
        "none yet, it comes from the installed game".into()
    };
    let mut rows = vec![String::new(), title(), String::new()];
    match app.config.friends.join {
        Some(host) => rows.push(row(
            "Server",
            format!("your friend's, at {}", paint(NAME, host)),
        )),
        None => rows.extend([row("Player", player), row("Game data", data)]),
    }
    rows.extend(friends(app).map(|text| row("Friends", text)));
    rows.push(row("Log", app.config.paths.log.display().to_string()));
    if app.config.emulator.enabled && app.emulator.is_none() {
        rows.push(row("Emulator", paint(BAD, NO_ADB)));
    }
    rows.push(String::new());
    let next = if app.emulator.is_some() {
        "Wait for the green line, then open the game."
    } else {
        "Open the game to play."
    };
    rows.push(format!(
        "  {next} Type {} to see the commands.",
        paint(NAME, "help")
    ));
    rows.push(String::new());
    rows.join("\n")
}

fn render(app: &App, event: &Event) -> String {
    let text = match event {
        Event::Created(name) => format!("{} {name}", paint(GOOD, "New player:")),
        Event::Moved(name) => format!(
            "{} {}",
            paint(NAME, name),
            paint(GOOD, "was moved to the new install of the game")
        ),
        Event::Joined(name) => format!("{} {}", paint(NAME, name), paint(GOOD, "is in the game")),
        Event::Left(name) => format!("{} left the game", paint(NAME, name)),
        Event::Matched(host, guest) => format!(
            "{} {} against {}",
            paint(TITLE, "Friend battle:"),
            paint(NAME, host),
            paint(NAME, guest)
        ),
        Event::Summoned {
            banner,
            drops,
            crystals,
        } => {
            format!(
                "{} {banner} ({}), {} CC left",
                paint(TITLE, "Summon:"),
                plural(*drops, "drop"),
                number(*crystals)
            )
        }
        Event::Failed(what) => {
            format!(
                "{} {what}, details are in {}",
                paint(BAD, "Something went wrong in"),
                app.config.paths.log.display()
            )
        }
        Event::Data(Supply::Waiting) => paint(
            FAINT,
            "No game data yet, open the game and let it download. This window will notice",
        ),
        Event::Data(Supply::Ready) => {
            format!("{} {}", paint(NAME, "Game data:"), contents(&app.master()))
        }
        Event::Data(Supply::Failed(why)) => {
            format!("{} {why}", paint(BAD, "Game data problem:"))
        }
        Event::Emulator(Link::Waiting) => paint(FAINT, "Waiting for the emulator to open"),
        Event::Emulator(Link::Ready) => paint(GOOD, "Emulator is ready, open the game"),
        Event::Emulator(Link::Prepared) => paint(
            GOOD,
            "The game is set up for this server, open (or restart) it",
        ),
        Event::Emulator(Link::NoGame) => format!(
            "{} install Dragon Ball Legends v{} in the emulator, this window will notice",
            paint(BAD, "No game:"),
            app.config.client.version
        ),
        Event::Emulator(Link::Broken(why)) => format!("{} {why}", paint(BAD, "Emulator problem:")),
    };
    let now = OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc());
    let clock = format!("{:02}:{:02}", now.hour(), now.minute());
    format!("{}  {text}", paint(FAINT, clock))
}

async fn answer(app: &App, line: &str) -> Result<(String, bool)> {
    let emulator = || app.emulator.as_ref().context(NO_ADB);
    Ok(match commands::run(app, line).map_err(Error::msg)? {
        Reply::Text(text) => (text, true),
        Reply::Restart => {
            let emulator = emulator()?;
            emulator.stop_game().await?;
            emulator.start_game().await?;
            (paint(GOOD, "Restarting the game"), true)
        }
        Reply::Delete => {
            let emulator = match &app.emulator {
                Some(emulator) if emulator.stop_game().await.is_ok() => Some(emulator),
                _ => None,
            };
            app.lock().start_over(&app.config.new_player)?;
            let text = match emulator {
                Some(emulator) => {
                    emulator.start_game().await?;
                    "Account deleted, the game restarts with a new one"
                }
                None => "Account deleted, open the game to start a new one",
            };
            (paint(GOOD, text), true)
        }
        Reply::Speed(speed) => {
            emulator()?.set_speed(speed, speed > 1).await?;
            let text = match speed {
                1 => "The game runs at normal speed".into(),
                _ => format!("The game runs at {speed}x, type speed 1 for normal"),
            };
            (paint(GOOD, text), true)
        }
        Reply::Disconnect => {
            emulator()?.disconnect().await?;
            (
                paint(
                    GOOD,
                    "The game is back to normal and uses the official servers",
                ),
                false,
            )
        }
        Reply::Stop => (String::new(), false),
    })
}

async fn execute(app: &App, line: &str) -> bool {
    match answer(app, line).await {
        Ok((text, stay)) => {
            if !text.is_empty() {
                anstream::println!("{text}\n");
            }
            stay
        }
        Err(why) => {
            anstream::println!("{} {why:#}\n", paint(BAD, "!"));
            true
        }
    }
}

async fn piped(app: Arc<App>, mut inbox: UnboundedReceiver<Event>) {
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut open = true;
    loop {
        tokio::select! {
            Some(event) = inbox.recv() => anstream::println!("{}", render(&app, &event)),
            line = lines.next_line(), if open => match line {
                Ok(Some(line)) => {
                    if !execute(&app, &line).await {
                        return;
                    }
                }
                _ => open = false,
            },
            _ = tokio::signal::ctrl_c() => return,
        }
    }
}

fn read_lines(
    app: &Arc<App>,
    editor: &mut Editor<Prompt, DefaultHistory>,
    runtime: &Handle,
) -> Result<()> {
    loop {
        match editor.readline(PROMPT) {
            Ok(line) => {
                editor.add_history_entry(&line)?;
                if !runtime.block_on(execute(app, &line)) {
                    return Ok(());
                }
            }
            Err(ReadlineError::Interrupted | ReadlineError::Eof) => return Ok(()),
            Err(e) => return Err(e.into()),
        }
    }
}

async fn typed(app: Arc<App>, mut inbox: UnboundedReceiver<Event>) -> Result<()> {
    let config = Config::builder()
        .completion_type(CompletionType::List)
        .history_ignore_space(true)
        .build();
    let mut editor = Editor::with_config(config)?;
    editor.set_helper(Some(Prompt(app.clone())));
    let mut printer = editor.create_external_printer()?;
    let events = app.clone();
    tokio::spawn(async move {
        while let Some(event) = inbox.recv().await {
            let _ = printer.print(format!("{}\n", render(&events, &event)));
        }
    });
    let (done, finished) = oneshot::channel();
    let runtime = Handle::current();
    std::thread::spawn(move || done.send(read_lines(&app, &mut editor, &runtime)));
    finished.await?
}

pub async fn run(app: Arc<App>, inbox: UnboundedReceiver<Event>) -> Result<()> {
    anstream::println!("{}", banner(&app));
    let terminal = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    if terminal {
        typed(app, inbox).await?;
    } else {
        piped(app, inbox).await;
    }
    anstream::println!("{}", paint(FAINT, "Saved and closed."));
    Ok(())
}
