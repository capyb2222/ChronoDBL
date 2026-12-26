use crate::app::{App, State};
use crate::config::{MINE, RANDOM};
use crate::console::style::{
    BAD, Cell, FAINT, GOOD, NAME, TITLE, number, paint, plural, rank, table,
};
use crate::data::cat;
use crate::data::master::{Character, Gear, Master, Supporter};
use crate::data::player::{MAX_SHARD, MAX_ZENKAI, Player};
use crate::data::text::fold;
use crate::rules::{equips, gacha, growth, supports};
use anstyle::Style;
use std::collections::BTreeSet;
use std::sync::Arc;
use time::OffsetDateTime;

const MOST_MONEY: i64 = i32::MAX as i64;
const MOST_TICKETS: i64 = 9999;
const MOST_SPEED: u32 = 100;
const SHOWN: usize = 20;
const ZENKAI_STARS: u8 = 7;
const NEEDS_STARS: &str = "The game turns Zenkai on at 7 stars, which takes Z Power.";
const RELOAD: &str = "Type restart to reload the game and see it.";
const REMOTE_RELOAD: &str = "They see it after restarting their game.";
const ANYWHERE: [&str; 5] = ["speed", "restart", "disconnect", "help", "stop"];

pub enum Reply {
    Text(String),
    Restart,
    Delete,
    Speed(u32),
    Disconnect,
    Stop,
}

type Outcome = Result<Reply, String>;

pub struct Command {
    pub name: &'static str,
    pub args: &'static str,
    about: &'static str,
    aliases: &'static [&'static str],
    run: fn(&App, &str) -> Outcome,
}

pub const COMMANDS: &[Command] = &[
    Command {
        name: "cc",
        args: "add|minus|set <amount>",
        about: "change your Chrono Crystals",
        aliases: &[],
        run: |app, args| wallet(app, args, "Chrono Crystals", cat::STONE),
    },
    Command {
        name: "zeny",
        args: "add|minus|set <amount>",
        about: "change your Zeny",
        aliases: &[],
        run: |app, args| wallet(app, args, "Zeny", cat::ZENY),
    },
    Command {
        name: "tickets",
        args: "add|minus|set <amount>",
        about: "change every ticket that works on an open banner",
        aliases: &["ticket"],
        run: tickets,
    },
    Command {
        name: "find",
        args: "<name>",
        about: "search characters, supporters and equipment",
        aliases: &["search"],
        run: find,
    },
    Command {
        name: "equipment",
        args: "<exact name>|all",
        about: "get an equipment with maxed effects",
        aliases: &["equip", "equips", "equipments"],
        run: equipment,
    },
    Command {
        name: "max",
        args: "<card or name>|owned|all",
        about: "level 5,000, 9,999 Z Power, Arts Boost 99",
        aliases: &[],
        run: max,
    },
    Command {
        name: "zenkai",
        args: "<card or name>|owned",
        about: "7,000 Zenkai Power for characters you own, nothing else",
        aliases: &[],
        run: zenkai,
    },
    Command {
        name: "supporter",
        args: "<name>|owned|all",
        about: "get supporters at level 99 with every illustration",
        aliases: &["supporters", "support"],
        run: supporter,
    },
    Command {
        name: "level",
        args: "<1-5000>",
        about: "set the level of every character you own",
        aliases: &[],
        run: level,
    },
    Command {
        name: "me",
        args: "",
        about: "show what you have",
        aliases: &["status"],
        run: me,
    },
    Command {
        name: "player",
        args: "[name]",
        about: "list the players, or pick the one your commands change",
        aliases: &["players"],
        run: player,
    },
    Command {
        name: "bot",
        args: "mine|random|<team>",
        about: "pick who you fight in PvP, Training",
        aliases: &["bots"],
        run: bot,
    },
    Command {
        name: "delete",
        args: "yes",
        about: "delete your account and restart the game with a new one",
        aliases: &[],
        run: delete,
    },
    Command {
        name: "speed",
        args: "<1-100>",
        about: "speed up the game and its animations, 1 is normal",
        aliases: &[],
        run: speed,
    },
    Command {
        name: "restart",
        args: "",
        about: "restart the game on the emulator",
        aliases: &["reload"],
        run: |_, _| Ok(Reply::Restart),
    },
    Command {
        name: "disconnect",
        args: "",
        about: "undo every change to the game and emulator, then close",
        aliases: &[],
        run: |_, _| Ok(Reply::Disconnect),
    },
    Command {
        name: "help",
        args: "",
        about: "show this list",
        aliases: &["?"],
        run: |_, _| Ok(Reply::Text(help())),
    },
    Command {
        name: "stop",
        args: "",
        about: "save and close the server",
        aliases: &["exit", "quit"],
        run: |_, _| Ok(Reply::Stop),
    },
];

pub fn run(app: &App, line: &str) -> Outcome {
    let line = line.trim();
    let (word, args) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let word = word.to_lowercase();
    if word.is_empty() {
        return Ok(Reply::Text(String::new()));
    }
    let command = COMMANDS
        .iter()
        .find(|c| c.name == word || c.aliases.contains(&word.as_str()))
        .ok_or_else(|| format!("There is no command called {word}. Type help to see them all."))?;
    if let Some(host) = app.config.friends.join
        && !ANYWHERE.contains(&command.name)
    {
        return Err(format!(
            "You play on the server at {host}, so {} has to be typed there.",
            command.name
        ));
    }
    tracing::info!("console: {line}");
    (command.run)(app, args.trim())
}

pub fn summary(p: &Player) -> String {
    format!(
        "{} CC, {} Zeny, {}, {}, {}",
        number(p.count(cat::STONE, 0)),
        number(p.zeny),
        plural(p.units.len(), "character"),
        plural(p.supports.len(), "supporter"),
        plural(p.equips.len(), "equip"),
    )
}

fn help() -> String {
    let rows: Vec<Vec<Cell>> = COMMANDS
        .iter()
        .map(|c| {
            vec![
                (NAME, c.name.into()),
                (FAINT, c.args.into()),
                (Style::new(), c.about.into()),
            ]
        })
        .collect();
    table(&rows).join("\n")
}

fn delete(app: &App, args: &str) -> Outcome {
    let state = app.lock();
    let p = state.current().ok_or_else(no_player)?;
    if p.remote {
        return Err(format!(
            "{} plays from another computer, so only your own account can be deleted.",
            p.name
        ));
    }
    if args.eq_ignore_ascii_case("yes") {
        return Ok(Reply::Delete);
    }
    Ok(Reply::Text(format!(
        "{} {}: {}\nType {} to start over with a new account.",
        paint(BAD, "This deletes"),
        paint(NAME, &p.name),
        summary(p),
        paint(NAME, "delete yes")
    )))
}

fn speed(_: &App, args: &str) -> Outcome {
    let text = args.trim_end_matches(['x', 'X']);
    match text.parse() {
        Ok(speed @ 1..=MOST_SPEED) => Ok(Reply::Speed(speed)),
        _ => Err(usage("speed")),
    }
}

fn usage(name: &str) -> String {
    let args = COMMANDS
        .iter()
        .find(|c| c.name == name)
        .map_or("", |c| c.args);
    format!("Use it like this: {name} {args}")
}

fn read<T>(app: &App, look: impl FnOnce(&Player) -> T) -> Result<T, String> {
    app.lock().current().map(look).ok_or_else(no_player)
}

fn data(app: &App) -> Result<Arc<Master>, String> {
    let master = app.master();
    if !master.is_ready() {
        return Err("The game data is not here yet. Open the game and let it download.".into());
    }
    Ok(master)
}

fn no_player() -> String {
    "There is no player yet. Open the game once, then try again.".into()
}

fn edit(app: &App, change: impl FnOnce(&mut Player) -> Result<String, String>) -> Outcome {
    let mut state = app.lock();
    let mut p = state.current().cloned().ok_or_else(no_player)?;
    let mut text = change(&mut p)?;
    p.changed_outside_the_game();
    state
        .store
        .save(&p)
        .map_err(|e| format!("Could not save: {e:#}"))?;
    if state.is_online(&p) {
        let tip = if p.remote { REMOTE_RELOAD } else { RELOAD };
        text = format!("{text}\n{}", paint(FAINT, tip));
    }
    state.players.insert(p.guid.clone(), p);
    Ok(Reply::Text(text))
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Change {
    Add(i64),
    Minus(i64),
    Set(i64),
}

impl Change {
    fn parse(args: &str) -> Option<Self> {
        let (verb, n) = args
            .rsplit_once(char::is_whitespace)
            .unwrap_or(("add", args));
        let n = amount(n)?;
        Some(match verb.trim() {
            "add" | "give" | "+" => Self::Add(n),
            "minus" | "remove" | "-" => Self::Minus(n),
            "set" | "=" => Self::Set(n),
            _ => return None,
        })
    }

    fn apply(self, have: i64, most: i64) -> i64 {
        match self {
            Self::Add(n) => have.saturating_add(n).min(most.max(have)),
            Self::Minus(n) => (have - n).max(0),
            Self::Set(n) => n.min(most),
        }
    }
}

fn amount(text: &str) -> Option<i64> {
    let text = text.to_lowercase().replace([',', '_'], "");
    let (digits, scale) = match text.strip_suffix(['k', 'm']) {
        Some(digits) if text.ends_with('k') => (digits, 1_000),
        Some(digits) => (digits, 1_000_000),
        None => (text.as_str(), 1),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<i64>().ok()?.checked_mul(scale)
}

fn settle(p: &mut Player, kind: i16, id: i32, change: Change, most: i64) -> (i64, i64) {
    let before = p.count(kind, id);
    let after = change.apply(before, most);
    if after < before {
        p.consume(kind, id, before - after);
    } else if after > before {
        p.add_item(kind, id, after - before);
    }
    (before, after)
}

fn shade(before: i64, after: i64) -> Style {
    if after < before { BAD } else { GOOD }
}

fn wallet(app: &App, args: &str, label: &str, kind: i16) -> Outcome {
    if args.is_empty() {
        return read(app, |p| {
            Reply::Text(format!("{label}: {}", number(p.count(kind, 0))))
        });
    }
    let name = if kind == cat::STONE { "cc" } else { "zeny" };
    let change = Change::parse(&args.to_lowercase()).ok_or_else(|| usage(name))?;
    edit(app, |p| {
        let (before, after) = settle(p, kind, 0, change, MOST_MONEY);
        Ok(format!(
            "{label}: {} -> {}",
            number(before),
            paint(shade(before, after), number(after))
        ))
    })
}

fn tickets(app: &App, args: &str) -> Outcome {
    let master = data(app)?;
    let ids = gacha::active_tickets(&master, OffsetDateTime::now_utc());
    let name = |id: &i32| {
        master
            .tickets
            .get(id)
            .cloned()
            .unwrap_or_else(|| format!("#{id}"))
    };
    if args.is_empty() {
        return read(app, |p| {
            let row = |id: &i32| {
                vec![
                    (NAME, name(id)),
                    (Style::new(), number(p.count(cat::GASHA_TICKET, *id))),
                ]
            };
            Reply::Text(table(&ids.iter().map(row).collect::<Vec<_>>()).join("\n"))
        });
    }
    let change = Change::parse(&args.to_lowercase()).ok_or_else(|| usage("tickets"))?;
    edit(app, |p| {
        let mut rows = Vec::new();
        for id in &ids {
            let (before, after) = settle(p, cat::GASHA_TICKET, *id, change, MOST_TICKETS);
            rows.push(vec![
                (NAME, name(id)),
                (FAINT, number(before)),
                (shade(before, after), number(after)),
            ]);
        }
        Ok(table(&rows).join("\n"))
    })
}

fn state(master: &Master, p: Option<&Player>, c: &Character) -> String {
    let Some((p, unit)) = p.and_then(|p| Some((p, p.units.get(&c.id)?))) else {
        return "not owned".into();
    };
    let power = number(p.count(cat::SHARD, c.id));
    let text = format!(
        "level {}, Z Power {power}/{}",
        number(unit.level as i64),
        number(MAX_SHARD)
    );
    match master.zenkai(c.id) {
        true => format!(
            "{text}, Zenkai {}/{}",
            number(p.count(cat::ZENKAI_SHARD, c.id)),
            number(MAX_ZENKAI)
        ),
        false => text,
    }
}

fn character(c: &Character) -> Vec<Cell> {
    vec![
        (Style::new(), c.card.clone()),
        (rank(c.rank()), c.rank().into()),
        (NAME, c.name.clone()),
    ]
}

fn gear(p: Option<&Player>, g: &Gear) -> Vec<Cell> {
    let have = p.map_or(0, |p| p.equips.values().filter(|e| e.id == g.id).count());
    let state = if have == 0 {
        "not owned".into()
    } else {
        format!("you have {have}")
    };
    vec![(NAME, g.label()), (FAINT, state)]
}

fn helper(master: &Master, p: Option<&Player>, s: &Supporter) -> Vec<Cell> {
    let state = match p.map_or(0, |p| supports::level(p, master, s.id)) {
        0 => "not owned".into(),
        level => format!("level {level}"),
    };
    vec![
        (Style::new(), s.card.clone()),
        (NAME, s.name.clone()),
        (FAINT, state),
    ]
}

fn listed(title: &str, mut rows: Vec<Vec<Cell>>) -> Option<String> {
    let total = rows.len();
    if total == 0 {
        return None;
    }
    rows.truncate(SHOWN);
    let mut lines = vec![paint(TITLE, title)];
    lines.extend(table(&rows));
    if total > SHOWN {
        lines.push(paint(
            FAINT,
            format!(
                "and {} more, add another word to narrow it down",
                total - SHOWN
            ),
        ));
    }
    Some(lines.join("\n"))
}

fn find(app: &App, query: &str) -> Outcome {
    if query.is_empty() {
        return Err(usage("find"));
    }
    let master = data(app)?;
    let state = app.lock();
    let p = state.current();
    let known = |c: &&Character| {
        let mut row = character(c);
        row.push((FAINT, self::state(&master, p, c)));
        row
    };
    let characters = master.find(query).iter().rev().map(known).collect();
    let supporters = master
        .find_supporters(query, OffsetDateTime::now_utc())
        .into_iter()
        .map(|s| helper(&master, p, s))
        .collect();
    let equipment = master.find_gear(query).iter().map(|g| gear(p, g)).collect();
    let parts: Vec<_> = [
        listed("Characters", characters),
        listed("Supporters", supporters),
        listed("Equipment", equipment),
    ]
    .into_iter()
    .flatten()
    .collect();
    if parts.is_empty() {
        return Err(format!("Nothing is called {query}."));
    }
    Ok(Reply::Text(parts.join("\n\n")))
}

fn equipment(app: &App, name: &str) -> Outcome {
    let full = || "Your equipment storage is full. Sell some in the game first.".to_string();
    if name.is_empty() {
        return Err(usage("equipment"));
    }
    let master = data(app)?;
    if name.eq_ignore_ascii_case("all") {
        return edit(app, |p| {
            let added = equips::give_missing(p, &master).ok_or_else(full)?;
            Ok(match added {
                0 => "You already have every equipment.".into(),
                n => format!("{} {}, maxed", paint(GOOD, "Added"), plural(n, "equip")),
            })
        });
    }
    let gear = named(&master, name)?;
    edit(app, |p| {
        let added = equips::give(p, &master, &gear).ok_or_else(full)?;
        let names: Vec<String> = gear.iter().map(|g| paint(NAME, g.label())).collect();
        Ok(format!(
            "{} {}, maxed: {}",
            paint(GOOD, "Added"),
            plural(added, "equip"),
            names.join(", ")
        ))
    })
}

fn named<'a>(master: &'a Master, name: &str) -> Result<Vec<&'a Gear>, String> {
    for name in [name, name.trim_matches('"')] {
        let exact = master.gear_named(name);
        if !exact.is_empty() {
            return Ok(exact);
        }
    }
    let close = master.find_gear(name);
    let names: BTreeSet<&str> = close.iter().map(|g| g.name.as_str()).collect();
    match names.len() {
        0 => Err(format!(
            "No equipment is called {name}. Try find with one word of its name."
        )),
        1 => Ok(close),
        _ => {
            let rows = names.iter().map(|n| vec![(NAME, n.to_string())]).collect();
            Err(listed("Which one? Type its full name:", rows).unwrap_or_default())
        }
    }
}

fn pick<'a>(master: &'a Master, who: &str) -> Result<&'a Character, String> {
    let found = master.find(who);
    let exact: Vec<_> = found
        .iter()
        .copied()
        .filter(|c| fold(&c.name) == fold(who))
        .collect();
    match (found.as_slice(), exact.as_slice()) {
        ([], _) => Err(format!("No character is called {who}.")),
        ([one], _) | (_, [one]) => Ok(one),
        _ => {
            let rows = found.iter().rev().map(|c| character(c)).collect();
            Err(listed("Which one? Type its card number:", rows).unwrap_or_default())
        }
    }
}

fn max(app: &App, who: &str) -> Outcome {
    let master = &*data(app)?;
    let word = who.to_lowercase();
    if who.is_empty() {
        return Err(usage("max"));
    }
    if word != "owned" && word != "all" {
        let c = pick(master, who)?;
        return edit(app, |p| {
            growth::max_unit(p, master, c.id);
            Ok(format!(
                "{} {}: {}",
                c.card,
                paint(NAME, &c.name),
                state(master, Some(p), c)
            ))
        });
    }
    edit(app, |p| {
        let ids: Vec<i32> = match word.as_str() {
            "owned" => p.units.keys().copied().collect(),
            _ => master.playable().map(|c| c.id).collect(),
        };
        let done = ids
            .iter()
            .filter(|id| growth::max_unit(p, master, **id))
            .count();
        Ok(format!(
            "{} {}",
            paint(GOOD, "Maxed"),
            plural(done, "character")
        ))
    })
}

fn asleep(p: &Player, master: &Master, id: i32) -> bool {
    master.stars(id, p.count(cat::SHARD, id)) < ZENKAI_STARS
}

fn zenkai(app: &App, who: &str) -> Outcome {
    let master = &*data(app)?;
    if who.is_empty() {
        return Err(usage("zenkai"));
    }
    if !matches!(who.to_lowercase().as_str(), "owned" | "all") {
        let c = pick(master, who)?;
        if !master.zenkai(c.id) {
            return Err(format!("{} {} has no Zenkai Awakening.", c.card, c.name));
        }
        return edit(app, |p| {
            if !growth::max_zenkai(p, master, c.id) {
                return Err(format!("You do not own {} {}.", c.card, c.name));
            }
            let text = state(master, Some(p), c);
            let text = format!("{} {}: {text}", c.card, paint(NAME, &c.name));
            Ok(match asleep(p, master, c.id) {
                true => format!("{text}\n{}", paint(FAINT, NEEDS_STARS)),
                false => text,
            })
        });
    }
    edit(app, |p| {
        let mut ids: Vec<i32> = p.units.keys().copied().collect();
        ids.retain(|id| growth::max_zenkai(p, master, *id));
        if ids.is_empty() {
            return Err("None of your characters has a Zenkai Awakening.".into());
        }
        let done = plural(ids.len(), "character");
        let text = format!("{} for {done}", paint(GOOD, "Zenkai Power is full"));
        Ok(
            match ids.iter().filter(|id| asleep(p, master, **id)).count() {
                0 => text,
                n => format!(
                    "{text}\n{}",
                    paint(
                        FAINT,
                        format!("{NEEDS_STARS} {n} of them are not there yet.")
                    )
                ),
            },
        )
    })
}

fn supporter(app: &App, who: &str) -> Outcome {
    if who.is_empty() {
        return Err(usage("supporter"));
    }
    let master = &*data(app)?;
    let now = OffsetDateTime::now_utc();
    let word = who.to_lowercase();
    if word != "owned" && word != "all" {
        let found = master.find_supporters(who, now);
        let [one] = found.as_slice() else {
            let rows = found.iter().map(|s| helper(master, None, s)).collect();
            return Err(listed("Which one? Type its card number:", rows)
                .unwrap_or_else(|| format!("No supporter is called {who}.")));
        };
        return edit(app, |p| {
            supports::max(p, master, one.id);
            let level = supports::level(p, master, one.id);
            Ok(format!("{}: level {level}", paint(NAME, &one.name)))
        });
    }
    edit(app, |p| {
        let ids: Vec<i32> = match word.as_str() {
            "owned" => p.supports.keys().copied().collect(),
            _ => master.usable_supporters(now).map(|s| s.id).collect(),
        };
        ids.iter().for_each(|id| supports::max(p, master, *id));
        Ok(format!(
            "{} {}",
            paint(GOOD, "Maxed"),
            plural(ids.len(), "supporter")
        ))
    })
}

fn level(app: &App, args: &str) -> Outcome {
    let level = amount(args)
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| (1..=growth::MAX_LEVEL).contains(n))
        .ok_or_else(|| usage("level"))?;
    let master = data(app)?;
    edit(app, |p| {
        growth::set_level(p, &master, level);
        Ok(format!(
            "{} is now level {}",
            plural(p.units.len(), "character"),
            number(level as i64)
        ))
    })
}

fn place(state: &State, p: &Player) -> Cell {
    match state.is_online(p) {
        true => (GOOD, "in game".into()),
        false => (FAINT, "offline".into()),
    }
}

fn me(app: &App, _: &str) -> Outcome {
    let state = app.lock();
    let p = state.current().ok_or_else(no_player)?;
    let (style, place) = place(&state, p);
    Ok(Reply::Text(format!(
        "{} ({}) {}\n{}",
        paint(NAME, &p.name),
        p.friend_code(),
        paint(style, place),
        summary(p)
    )))
}

fn player(app: &App, who: &str) -> Outcome {
    let mut state = app.lock();
    let current = state.current().ok_or_else(no_player)?.uid;
    let mut players: Vec<&Player> = state.players.values().collect();
    players.sort_by_key(|p| p.uid);
    if who.is_empty() {
        let row = |p: &&Player| {
            let mark = if p.uid == current { "chosen" } else { "" };
            let cells = [(NAME, p.name.clone()), (Style::new(), p.friend_code())];
            let rest = [place(&state, p), (TITLE, mark.into())];
            cells.into_iter().chain(rest).collect()
        };
        let rows: Vec<Vec<Cell>> = players.iter().map(row).collect();
        return Ok(Reply::Text(table(&rows).join("\n")));
    }
    players.retain(|p| p.friend_code() == who || fold(&p.name) == fold(who));
    let [one] = players.as_slice() else {
        return Err(match players.len() {
            0 => format!("No player is called {who}. Type player to see them all."),
            _ => format!("Several players are called {who}. Use the number next to the name."),
        });
    };
    let (guid, name) = (one.guid.clone(), one.name.clone());
    state.choose(&guid);
    Ok(Reply::Text(format!(
        "Your commands now change {}",
        paint(NAME, name)
    )))
}

fn bot(app: &App, who: &str) -> Outcome {
    let bots = &app.config.bots;
    if who.is_empty() {
        let master = data(app)?;
        let chosen = app.lock().opponent.clone();
        let entry = |name: &str, about: String| {
            let mark = if name == chosen { "chosen" } else { "" };
            format!(
                "{} {}\n  {}",
                paint(NAME, name),
                paint(TITLE, mark),
                paint(FAINT, about)
            )
        };
        let mut lines = vec![entry(MINE, "a copy of the party you pick".into())];
        if !bots.teams.is_empty() {
            lines.push(entry(
                RANDOM,
                "one of these teams, a new one each time".into(),
            ));
        }
        for team in &bots.teams {
            let names = team.cards.iter().map(|card| match master.card(card) {
                Some(c) => c.name.clone(),
                None => format!("no card is called {card}"),
            });
            lines.push(entry(&team.name, names.collect::<Vec<_>>().join(", ")));
        }
        return Ok(Reply::Text(lines.join("\n")));
    }
    let Some(choice) = bots.choice(who) else {
        return Err(format!(
            "No bot team is called {who}. Type bot to see them all."
        ));
    };
    let text = match choice.as_str() {
        MINE => "a copy of your own party",
        RANDOM => "a random popular team",
        team => team,
    };
    let text = format!("Training is now against {}", paint(NAME, text));
    app.lock().opponent = choice;
    Ok(Reply::Text(text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use std::path::PathBuf;
    use tokio::sync::mpsc::unbounded_channel;

    struct Game {
        app: App,
        saves: PathBuf,
    }

    impl Drop for Game {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.saves);
        }
    }

    impl Game {
        fn empty() -> Self {
            let mut config = Config::sample();
            let saves =
                std::env::temp_dir().join(format!("legends-{:016x}", rand::random::<u64>()));
            config.paths.players = saves.clone();
            config.emulator.enabled = false;
            Self {
                app: App::new(config, unbounded_channel().0).unwrap(),
                saves,
            }
        }

        fn new() -> Self {
            let game = Self::empty();
            let p = Player::sample();
            let mut state = game.app.lock();
            let line = state.sit(&p.guid);
            state.leave(&line);
            state.players.insert(p.guid.clone(), p);
            drop(state);
            game
        }

        fn say(&self, line: &str) -> Result<String, String> {
            match run(&self.app, line)? {
                Reply::Text(text) => Ok(anstream::adapter::strip_str(&text).to_string()),
                _ => Ok(String::new()),
            }
        }

        fn count(&self, kind: i16, id: i32) -> i64 {
            self.app.lock().current().unwrap().count(kind, id)
        }

        fn equips(&self) -> usize {
            self.app.lock().current().unwrap().equips.len()
        }
    }

    #[test]
    fn crystals_go_up_and_down_but_never_below_zero() {
        let g = Game::new();
        assert_eq!(
            g.say("cc add 50000").unwrap(),
            "Chrono Crystals: 100,000 -> 150,000"
        );
        g.say("CC minus 20,000").unwrap();
        assert_eq!(g.count(cat::STONE, 0), 130_000);
        g.say("cc add 5k").unwrap();
        assert_eq!(g.count(cat::STONE, 0), 135_000);
        g.say("cc minus 99m").unwrap();
        assert_eq!(g.count(cat::STONE, 0), 0);
        g.say("cc set 7").unwrap();
        assert_eq!(g.say("cc").unwrap(), "Chrono Crystals: 7");
        for bad in [
            "cc add",
            "cc add -5",
            "cc add lots",
            "cc steal 5",
            "cc add 99999999999999999999",
        ] {
            assert!(g.say(bad).is_err(), "{bad}");
        }
        assert_eq!(g.count(cat::STONE, 0), 7);
    }

    #[test]
    fn a_bot_team_is_picked_by_name() {
        let g = Game::new();
        assert!(g.say("bot").unwrap().contains("mine chosen"));
        let team = g.app.config.bots.teams[0].name.clone();
        g.say(&format!("bot {}", team.to_uppercase())).unwrap();
        assert_eq!(g.app.lock().opponent, team);
        assert!(!g.say("bots").unwrap().contains("no card is called"));
        assert!(g.say("bot nobody").is_err());
        assert_eq!(g.app.lock().opponent, team);
        g.say("bot Random").unwrap();
        assert_eq!(g.app.lock().opponent, RANDOM);
    }

    #[test]
    fn a_huge_amount_stops_at_the_limit() {
        let g = Game::new();
        g.say("cc add 9223372036854775807").unwrap();
        assert_eq!(g.count(cat::STONE, 0), MOST_MONEY);
    }

    #[test]
    fn equipment_is_given_by_exact_name() {
        let g = Game::new();
        let text = g.say("equipment Outta the Way!").unwrap();
        assert!(text.contains("Outta the Way! (Awakened)"), "{text}");
        let one = g.equips();
        assert!(one >= 2);
        g.say("equip \"outta the way!\"").unwrap();
        assert_eq!(g.equips(), one * 2);
        assert!(g.say("equipment way").unwrap_err().contains("Which one?"));
        assert!(g.say("equipment no such thing").is_err());
        assert!(g.say("equipment").is_err());
        assert_eq!(g.equips(), one * 2);
    }

    #[test]
    fn every_equipment_can_be_typed_by_its_name() {
        let g = Game::empty();
        let master = g.app.master();
        for gear in master.usable_gear() {
            let found = named(&master, &gear.name).unwrap();
            assert!(found.iter().any(|f| f.id == gear.id), "{}", gear.name);
            assert!(!gear.name.starts_with('#'), "{}", gear.id);
        }
    }

    #[test]
    fn every_character_can_be_picked_by_card() {
        let g = Game::empty();
        let master = g.app.master();
        for c in master.playable() {
            assert_eq!(pick(&master, &c.card.to_lowercase()).unwrap().id, c.id);
        }
    }

    #[test]
    fn max_and_zenkai_need_one_clear_character() {
        let g = Game::new();
        assert!(g.say("max goku").unwrap_err().contains("Which one?"));
        assert!(
            g.say("zenkai DBL102-04U")
                .unwrap_err()
                .contains("no Zenkai")
        );
        let text = g.say("max dbl102-04u").unwrap();
        assert!(
            text.contains("Super Saiyan 4 Goku") && text.contains("level 5,000"),
            "{text}"
        );
        assert_eq!(g.count(cat::SHARD, 756), MAX_SHARD);
        let master = g.app.master();
        let able = master.playable().find(|c| master.zenkai(c.id)).unwrap();
        let zenkai = format!("zenkai {}", able.card);
        assert!(g.say(&zenkai).unwrap_err().contains("do not own"));
        assert!(g.say("zenkai owned").is_err());
        g.say(&format!("max {}", able.card)).unwrap();
        assert_eq!(g.count(cat::ZENKAI_SHARD, able.id), 0);
        assert!(!g.say(&zenkai).unwrap().contains(NEEDS_STARS));
        assert_eq!(g.count(cat::ZENKAI_SHARD, able.id), MAX_ZENKAI);
        assert!(g.say("find ssj4 goku").unwrap().contains("DBL102-04U"));
    }

    #[test]
    fn commands_change_the_chosen_player() {
        let g = Game::new();
        let friend = Player {
            guid: "f".into(),
            uid: 2,
            name: "Player 2".into(),
            remote: true,
            ..Player::sample()
        };
        g.app.lock().players.insert("f".into(), friend);
        assert_eq!(g.say("player").unwrap().lines().count(), 2);
        assert!(g.say("player nobody").is_err());
        assert!(g.say("player player 2").unwrap().contains("Player 2"));
        g.say("cc set 7").unwrap();
        assert!(g.say("delete yes").is_err());
        g.say("player 00000001").unwrap();
        assert_ne!(g.count(cat::STONE, 0), 7);
        assert_eq!(g.app.lock().players["f"].count(cat::STONE, 0), 7);
    }

    #[test]
    fn a_joined_server_keeps_its_own_accounts() {
        let mut g = Game::new();
        g.app.config.friends.join = Some(std::net::Ipv4Addr::LOCALHOST);
        assert!(g.say("cc add 5").unwrap_err().contains("127.0.0.1"));
        assert!(matches!(run(&g.app, "restart"), Ok(Reply::Restart)));
        assert!(matches!(run(&g.app, "disconnect"), Ok(Reply::Disconnect)));
    }

    #[test]
    fn supporters_are_found_and_maxed_by_name() {
        let g = Game::new();
        assert!(g.say("supporter bul").unwrap_err().contains("Which one?"));
        assert!(g.say("supporter nobody").is_err());
        assert!(g.say("supporter").is_err());
        assert_eq!(g.say("supporter babidi").unwrap(), "Babidi: level 99");
        assert!(g.say("find babidi").unwrap().contains("level 99"));
        g.say("supporters all").unwrap();
        let state = g.app.lock();
        let p = state.current().unwrap();
        let master = g.app.master();
        let all = master.usable_supporters(OffsetDateTime::now_utc());
        assert!(all.count() >= 20);
        assert!(
            p.supports
                .keys()
                .all(|id| supports::level(p, &master, *id) == 99)
        );
    }

    #[test]
    fn the_reload_tip_only_shows_while_playing() {
        let g = Game::new();
        assert!(!g.say("tickets add 5").unwrap().contains("restart"));
        g.app.lock().sit("t");
        assert!(g.say("tickets add 5").unwrap().contains("restart"));
    }

    #[test]
    fn tickets_change_for_every_open_banner() {
        let g = Game::new();
        g.say("tickets add 30").unwrap();
        g.say("tickets minus 10").unwrap();
        let ids = gacha::active_tickets(&g.app.master(), OffsetDateTime::now_utc());
        assert!(ids.iter().all(|id| g.count(cat::GASHA_TICKET, *id) == 20));
        assert_eq!(g.say("tickets").unwrap().lines().count(), ids.len());
    }

    #[test]
    fn odd_input_is_answered_politely() {
        let g = Game::empty();
        assert!(g.say("   ").unwrap().is_empty());
        assert!(g.say("dance").unwrap_err().contains("help"));
        assert!(
            g.say("cc add 5")
                .unwrap_err()
                .contains("Open the game once")
        );
        let help = g.say("help").unwrap();
        assert!(COMMANDS.iter().all(|c| help.contains(c.name)));
    }

    #[test]
    fn changes_are_saved_to_disk() {
        let g = Game::new();
        g.say("zeny set 5").unwrap();
        let saved = crate::data::store::Store::new(&g.saves)
            .unwrap()
            .load_all()
            .unwrap();
        assert_eq!(saved[0].zeny, 5);
    }

    #[test]
    fn deleting_asks_first() {
        let g = Game::new();
        assert!(g.say("delete").unwrap().contains("delete yes"));
        assert!(g.say("delete account").unwrap().contains("delete yes"));
        assert!(matches!(run(&g.app, "delete yes"), Ok(Reply::Delete)));
        assert!(Game::empty().say("delete yes").is_err());
    }

    #[test]
    fn commands_wait_for_the_game_data() {
        let g = Game::new();
        g.app.set_master(Master::default());
        for line in [
            "find goku",
            "tickets",
            "equipment all",
            "max all",
            "supporter all",
            "level 5000",
        ] {
            assert!(g.say(line).unwrap_err().contains("not here yet"), "{line}");
        }
        assert!(g.say("cc add 5").is_ok());
        assert!(g.say("me").is_ok());
    }
}
