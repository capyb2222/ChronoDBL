use crate::config::{Config, NewPlayer};
use crate::data::master::Master;
use crate::data::player::Player;
use crate::data::store::Store;
use crate::emulator::{Emulator, Link};
use crate::net::handlers::Cache;
use anyhow::{Context, Result, bail};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use tokio::sync::mpsc::UnboundedSender;

const CONSENT: &str = "gdpr_";

pub enum Event {
    Created(String),
    Moved(String),
    Joined(String),
    Left(String),
    Summoned {
        banner: String,
        drops: usize,
        crystals: i64,
    },
    Failed(String),
    Data(Supply),
    Emulator(Link),
}

#[derive(Clone, PartialEq)]
pub enum Supply {
    Waiting,
    Ready,
    Failed(String),
}

pub struct State {
    pub players: HashMap<String, Player>,
    pub tokens: HashMap<String, String>,
    pub store: Store,
    pub cache: Cache,
    current: Option<String>,
    online: Vec<String>,
}

impl State {
    pub fn join(&mut self, guid: &str) {
        self.current = Some(guid.into());
        self.online.push(guid.into());
    }

    pub fn leave(&mut self, guid: &str) {
        if let Some(i) = self.online.iter().position(|g| g == guid) {
            self.online.remove(i);
        }
    }

    pub fn name(&self, guid: &str) -> String {
        self.players
            .get(guid)
            .map_or(String::new(), |p| p.name.clone())
    }

    pub fn current(&self) -> Option<&Player> {
        self.players.get(self.current.as_ref()?)
    }

    pub fn adopt(&mut self, guid: &str) -> Result<Option<String>> {
        if self.players.contains_key(guid) {
            return Ok(None);
        }
        let Some(old) = self.current().filter(|p| !self.is_online(p)) else {
            return Ok(None);
        };
        let (old, mut player) = (old.guid.clone(), old.clone());
        player.guid = guid.into();
        self.store.save(&player)?;
        self.store.remove(&old)?;
        self.players.remove(&old);
        let name = player.name.clone();
        self.players.insert(guid.into(), player);
        self.current = Some(guid.into());
        Ok(Some(name))
    }

    pub fn start_over(&mut self, new: &NewPlayer) -> Result<()> {
        let old = self.current().context("there is no player yet")?;
        let mut player = Player::create(&old.guid, old.uid, new);
        for (category, version) in &old.versions {
            let fresh = player.versions.entry(*category).or_insert(0);
            *fresh = (*fresh).max(version + 1);
        }
        let consent = old.kvs.iter().filter(|(k, _)| k.starts_with(CONSENT));
        player
            .kvs
            .extend(consent.map(|(k, v)| (k.clone(), v.clone())));
        self.store.retire(&player.guid)?;
        self.store.save(&player)?;
        self.players.insert(player.guid.clone(), player);
        Ok(())
    }

    pub fn is_online(&self, p: &Player) -> bool {
        self.online.contains(&p.guid)
    }
}

pub struct App {
    pub config: Config,
    pub emulator: Option<Emulator>,
    pub events: UnboundedSender<Event>,
    master: RwLock<Arc<Master>>,
    state: Mutex<State>,
}

impl App {
    pub fn new(config: Config, events: UnboundedSender<Event>) -> Result<Self> {
        let emulator = Emulator::find(&config);
        let folder = &config.paths.master;
        let master = Master::open(folder, config.client.master_version)?;
        if master.is_none() && emulator.is_none() {
            bail!(
                "there is no game data in {}, and no adb to read it from the game, check [emulator] in config.toml",
                folder.display()
            );
        }
        let store = Store::new(&config.paths.players)?;
        let players = store.load_all()?;
        Ok(Self {
            emulator,
            config,
            master: RwLock::new(Arc::new(master.unwrap_or_default())),
            events,
            state: Mutex::new(State {
                current: players.last().map(|p| p.guid.clone()),
                players: players.into_iter().map(|p| (p.guid.clone(), p)).collect(),
                tokens: HashMap::new(),
                store,
                cache: HashMap::new(),
                online: Vec::new(),
            }),
        })
    }

    pub fn master(&self) -> Arc<Master> {
        self.master
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn set_master(&self, master: Master) {
        *self.master.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(master);
    }

    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn say(&self, event: Event) {
        let _ = self.events.send(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use tokio::sync::mpsc::unbounded_channel;

    #[test]
    fn a_deleted_account_starts_over_and_leaves_a_backup() {
        let mut config = Config::sample();
        let saves = std::env::temp_dir().join(format!("legends-{:016x}", rand::random::<u64>()));
        config.paths.players = saves.clone();
        config.emulator.enabled = false;
        let app = App::new(config, unbounded_channel().0).unwrap();
        let mut state = app.lock();
        assert!(state.start_over(&app.config.new_player).is_err());
        let mut old = Player {
            zeny: 77,
            ..Player::sample()
        };
        old.versions.insert(3, i32::MAX - 1);
        for key in ["gdpr_last_ver", "favorite_support_setting"] {
            old.kvs.insert(key.into(), "1".into());
        }
        let guid = old.guid.clone();
        state.store.save(&old).unwrap();
        state.players.insert(guid.clone(), old.clone());
        state.join(&guid);
        state.start_over(&app.config.new_player).unwrap();

        let new = state.current().unwrap();
        assert_eq!((&new.guid, new.uid), (&guid, old.uid));
        assert_eq!(new.zeny, app.config.new_player.zeny);
        assert_eq!(new.units.len(), 1);
        assert!(new.kvs.keys().eq(["gdpr_last_ver"]));
        assert!(old.versions.iter().all(|(c, v)| new.versions[c] > *v));
        assert_eq!(state.store.load_all().unwrap().len(), 1);
        let files = std::fs::read_dir(&saves).unwrap().flatten();
        let backup: Vec<PathBuf> = files
            .map(|f| f.path())
            .filter(|p| p.extension().is_some_and(|x| x == "bak"))
            .collect();
        let kept: Player = serde_json::from_slice(&std::fs::read(&backup[0]).unwrap()).unwrap();
        assert_eq!((backup.len(), kept.zeny), (1, 77));
        std::fs::remove_dir_all(saves).unwrap();
    }

    #[test]
    fn a_reinstalled_game_keeps_the_save() {
        let mut config = Config::sample();
        let saves = std::env::temp_dir().join(format!("legends-{:016x}", rand::random::<u64>()));
        config.paths.players = saves.clone();
        config.emulator.enabled = false;
        let first = App::new(config.clone(), unbounded_channel().0).unwrap();
        assert!(first.lock().adopt("new").unwrap().is_none());
        let old = Player {
            guid: "old".into(),
            zeny: 77,
            ..Player::sample()
        };
        first.lock().store.save(&old).unwrap();

        let app = App::new(config, unbounded_channel().0).unwrap();
        let mut state = app.lock();
        state.join("old");
        assert!(state.adopt("new").unwrap().is_none());
        state.leave("old");
        assert!(state.adopt("old").unwrap().is_none());
        assert_eq!(state.adopt("new").unwrap(), Some(old.name.clone()));
        assert_eq!(state.current().unwrap().guid, "new");
        let saved = state.store.load_all().unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!((saved[0].guid.as_str(), saved[0].zeny), ("new", 77));
        std::fs::remove_dir_all(saves).unwrap();
    }

    #[test]
    fn no_data_and_no_emulator_is_refused() {
        let mut config = Config::sample();
        let dir = std::env::temp_dir().join(format!("legends-{:016x}", rand::random::<u64>()));
        config.paths.players = dir.clone();
        config.paths.master = dir.join("master");
        config.emulator.enabled = false;
        let why = App::new(config, unbounded_channel().0).err().unwrap();
        assert!(why.to_string().contains("no game data"));
        assert!(!dir.exists());
    }
}
