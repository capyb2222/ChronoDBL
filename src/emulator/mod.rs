mod adb;
mod files;
mod game;
mod hosts;
mod speed;

use crate::app::{App, Event, Supply};
use crate::config::Config;
use crate::data::master::Master;
use adb::Adb;
use anyhow::Result;
use files::Files;
use game::Game;
use hosts::Hosts;
use speed::{NORMAL, Running, Speed};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard};
use std::time::Duration;
use tokio::sync::Mutex;
use tokio::time::sleep;

const RETRY: Duration = Duration::from_secs(4);
const RECHECK: Duration = Duration::from_secs(10);
const HOLD: Duration = Duration::from_secs(1);

#[derive(Clone, PartialEq)]
pub enum Link {
    Waiting,
    NoGame,
    Ready,
    Prepared,
    Broken(String),
}

impl Link {
    fn is_up(&self) -> bool {
        matches!(self, Self::Ready | Self::Prepared)
    }
}

#[derive(Clone, PartialEq)]
pub struct Dial {
    pub speed: u32,
    pub active: bool,
    pub busy: bool,
    pub problem: Option<String>,
}

pub struct Emulator {
    adb: Adb,
    hosts: Hosts,
    game: Game,
    files: Files,
    speed: Speed,
    wanted: Mutex<bool>,
    running: Mutex<Option<Running>>,
    dial: StdMutex<Dial>,
}

impl Emulator {
    pub fn find(config: &Config) -> Option<Self> {
        let settings = &config.emulator;
        if !settings.enabled {
            return None;
        }
        Some(Self {
            adb: Adb::find(&settings.adb, &settings.serial)?,
            hosts: Hosts::new(config),
            game: Game::new(config),
            files: Files::new(config),
            speed: Speed::new(config),
            wanted: Mutex::new(true),
            running: Mutex::new(None),
            dial: StdMutex::new(Dial {
                speed: settings.speed.start,
                active: false,
                busy: false,
                problem: None,
            }),
        })
    }

    async fn prepare(&self) -> Result<Link> {
        let Some(install) = self.game.find(&self.adb).await? else {
            return Ok(Link::NoGame);
        };
        let patched = self.game.patch(&self.adb, &install).await?;
        let redirected = self.hosts.redirect(&self.adb).await?;
        Ok(if patched || redirected {
            Link::Prepared
        } else {
            Link::Ready
        })
    }

    async fn check(&self) -> Option<Link> {
        let wanted = self.wanted.lock().await;
        if !*wanted {
            return None;
        }
        if !self.adb.is_open().await {
            return Some(Link::Waiting);
        }
        let link = self.prepare().await;
        Some(link.unwrap_or_else(|e| Link::Broken(format!("{e:#}"))))
    }

    async fn import(&self, config: &Config) -> Result<Option<Master>> {
        self.adb.become_root().await?;
        let Some(source) = self.files.source(&self.adb).await? else {
            return Ok(None);
        };
        let (dir, version) = (config.paths.master.clone(), config.client.master_version);
        let load = move || {
            source.save(&dir, version)?;
            Master::open(&dir, version)
        };
        tokio::task::spawn_blocking(load).await?
    }

    async fn supply(&self, app: &App) -> Supply {
        match self.import(&app.config).await {
            Ok(Some(master)) => {
                app.set_master(master);
                tracing::info!("game data read from the installed game");
                Supply::Ready
            }
            Ok(None) => Supply::Waiting,
            Err(e) => Supply::Failed(format!("{e:#}")),
        }
    }

    pub async fn disconnect(&self) -> Result<()> {
        let mut wanted = self.wanted.lock().await;
        self.adb.require_open().await?;
        self.hosts.restore(&self.adb).await?;
        if let Some(install) = self.game.find(&self.adb).await? {
            self.game.restore(&self.adb, &install).await?;
        }
        *wanted = false;
        Ok(())
    }

    pub async fn stop_game(&self) -> Result<()> {
        self.adb.require_open().await?;
        self.game.stop(&self.adb).await
    }

    pub async fn start_game(&self) -> Result<()> {
        self.game.start(&self.adb).await
    }

    pub fn dial(&self) -> MutexGuard<'_, Dial> {
        self.dial.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub async fn set_speed(&self, speed: u32, active: bool) -> Result<()> {
        self.dial().busy = true;
        let done = self.apply(speed, active).await;
        let mut dial = self.dial();
        dial.busy = false;
        dial.problem = done.as_ref().err().map(|e| format!("{e:#}"));
        done
    }

    async fn apply(&self, speed: u32, active: bool) -> Result<()> {
        let mut running = self.running.lock().await;
        if active {
            self.adb.require_open().await?;
            let game = self.speed.find(&self.adb).await?;
            game.set(&self.adb, speed as f32).await?;
            *running = Some(game);
            self.dial().speed = speed;
            tracing::info!("the game runs at {speed}x");
        } else if let Some(game) = running.take()
            && game.get(&self.adb).await?.is_some()
        {
            game.set(&self.adb, NORMAL).await?;
            tracing::info!("the game runs at normal speed");
        }
        self.dial().active = active;
        Ok(())
    }

    async fn hold(&self) {
        let mut running = self.running.lock().await;
        let Some(game) = running.as_ref() else {
            return;
        };
        match game.get(&self.adb).await {
            Ok(Some(NORMAL)) => {
                let speed = self.dial().speed;
                let _ = game.set(&self.adb, speed as f32).await;
            }
            Ok(None) => {
                *running = None;
                self.dial().active = false;
            }
            _ => {}
        }
    }

    pub async fn release(&self) {
        if self.dial().active {
            let _ = self.set_speed(0, false).await;
        }
    }
}

pub async fn hold_speed(app: Arc<App>) {
    let Some(emulator) = &app.emulator else {
        return;
    };
    loop {
        sleep(HOLD).await;
        emulator.hold().await;
    }
}

pub async fn watch(app: Arc<App>) {
    let Some(emulator) = &app.emulator else {
        return;
    };
    let joined = app.config.friends.join.is_some();
    let mut last = None;
    let mut supply = None;
    while let Some(link) = emulator.check().await {
        if link.is_up() && !joined && !app.master().is_ready() {
            let now = Some(emulator.supply(&app).await);
            if supply != now {
                supply = now;
                supply.iter().for_each(|s| app.say(Event::Data(s.clone())));
            }
        }
        let still_up = link == Link::Ready && last.as_ref().is_some_and(Link::is_up);
        if !still_up && last.as_ref() != Some(&link) {
            app.say(Event::Emulator(link.clone()));
        }
        let settled = link.is_up() && supply != Some(Supply::Waiting);
        sleep(if settled { RECHECK } else { RETRY }).await;
        last = Some(link);
    }
}
