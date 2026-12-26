use crate::data::text::fold;
use crate::hex;
use anyhow::{Context, Result, bail};
use serde::de::Error;
use serde::{Deserialize, Deserializer};
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, ToSocketAddrs};
use std::path::{Path, PathBuf};

pub const FILE: &str = "config.toml";
pub const DEFAULT: &str = include_str!("../config.toml");
pub const MINE: &str = "mine";
pub const RANDOM: &str = "random";

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub server: Server,
    #[serde(default)]
    pub friends: Friends,
    #[serde(default)]
    pub bots: Bots,
    pub paths: Paths,
    pub client: Client,
    pub new_player: NewPlayer,
    pub emulator: Emulator,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Server {
    pub bind: IpAddr,
    pub login_port: u16,
    pub game_port: u16,
    pub public_address: Ipv4Addr,
    pub single_player: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Friends {
    #[serde(deserialize_with = "address")]
    pub join: Option<Ipv4Addr>,
    #[serde(deserialize_with = "address")]
    pub address: Option<Ipv4Addr>,
    pub relay_ports: [u16; 2],
}

impl Default for Friends {
    fn default() -> Self {
        Self {
            join: None,
            address: None,
            relay_ports: [34212, 34231],
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Bots {
    pub opponent: String,
    pub teams: Vec<Team>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Team {
    pub name: String,
    pub cards: Vec<String>,
}

impl Default for Bots {
    fn default() -> Self {
        Self {
            opponent: MINE.into(),
            teams: Vec::new(),
        }
    }
}

impl Bots {
    pub fn team(&self, name: &str) -> Option<&Team> {
        self.teams.iter().find(|t| fold(&t.name) == fold(name))
    }

    pub fn choice(&self, name: &str) -> Option<String> {
        let word = fold(name);
        match word.as_str() {
            MINE => Some(word),
            RANDOM if !self.teams.is_empty() => Some(word),
            _ => self.team(name).map(|t| t.name.clone()),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Paths {
    pub master: PathBuf,
    pub players: PathBuf,
    pub log: PathBuf,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Client {
    pub version: String,
    pub domain: String,
    pub login_host: String,
    pub region: String,
    pub language: String,
    pub master_version: i32,
    pub asset_version: i32,
    pub rom_version: i32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewPlayer {
    pub name: String,
    pub character: i32,
    pub chrono_crystals: i64,
    pub zeny: i64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Emulator {
    pub enabled: bool,
    pub adb: Vec<PathBuf>,
    pub serial: String,
    pub package: String,
    pub patches: Vec<Patch>,
    pub files: Files,
    pub speed: Speed,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Files {
    pub index: String,
    pub names: String,
    pub metadata: String,
    pub key: u64,
    pub iv: u64,
    pub groups: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Speed {
    pub key: String,
    pub window: String,
    pub start: u32,
    pub choices: Vec<u32>,
    pub clocks: Vec<Clock>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clock {
    pub library: String,
    pub manager: u64,
    pub scale: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Patch {
    pub library: String,
    pub offset: u64,
    #[serde(deserialize_with = "bytes")]
    pub original: Vec<u8>,
    #[serde(deserialize_with = "bytes")]
    pub patched: Vec<u8>,
}

fn bytes<'de, D: Deserializer<'de>>(input: D) -> Result<Vec<u8>, D::Error> {
    let text = String::deserialize(input)?;
    hex::decode(&text).ok_or_else(|| D::Error::custom(format!("{text} is not a list of hex bytes")))
}

fn address<'de, D: Deserializer<'de>>(input: D) -> Result<Option<Ipv4Addr>, D::Error> {
    let text = String::deserialize(input)?;
    match text.trim() {
        "" => Ok(None),
        ip => ip
            .parse()
            .map(Some)
            .map_err(|_| D::Error::custom(format!("{ip} is not an address like 192.168.1.20"))),
    }
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            std::fs::write(path, DEFAULT)
                .with_context(|| format!("creating {}", path.display()))?;
        }
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let mut config: Self =
            toml::from_str(&text).with_context(|| format!("{} has a mistake", path.display()))?;
        let bots = &mut config.bots;
        let Some(opponent) = bots.choice(&bots.opponent) else {
            bail!(
                "{} has a mistake: there is no bot team called {}",
                path.display(),
                bots.opponent
            );
        };
        bots.opponent = opponent;
        Ok(config)
    }

    #[cfg(test)]
    pub fn sample() -> Self {
        let mut config: Self = toml::from_str(DEFAULT).unwrap();
        config.paths.master = root().join(config.paths.master);
        config
    }

    pub fn hosts(&self) -> Vec<String> {
        let ip = self.server.public_address.to_string().replace('.', "-");
        [&self.client.login_host, &ip]
            .map(|h| format!("{h}.{}", self.client.domain))
            .into()
    }
}

pub fn own_addresses() -> Vec<Ipv4Addr> {
    let name = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME"));
    let found = (name.unwrap_or_default().as_str(), 0u16).to_socket_addrs();
    let ips = found.into_iter().flatten().filter_map(|a| match a.ip() {
        IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_link_local() => Some(ip),
        _ => None,
    });
    ips.collect()
}

pub fn root() -> PathBuf {
    let here = std::env::current_dir().unwrap_or_default();
    let exe = std::env::current_exe().unwrap_or_default();
    here.ancestors()
        .chain(exe.ancestors())
        .find(|d| d.join(FILE).exists())
        .map_or(here.clone(), Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_config_is_valid_and_names_both_hosts() {
        let c = Config::sample();
        assert!(c.server.bind.is_loopback());
        assert_eq!(c.hosts()[1], "10-0-2-2.dblgnds.channel.or.jp");
        assert!(c.friends.join.is_none() && c.friends.address.is_none());
        let speed = &c.emulator.speed;
        assert!(speed.choices.contains(&speed.start));
        assert_eq!(c.bots.choice(&c.bots.opponent), Some(MINE.into()));
    }

    #[test]
    fn a_bot_team_is_found_by_name_and_old_configs_copy_the_player() {
        let bots = Config::sample().bots;
        let team = &bots.teams[0].name;
        assert_eq!(bots.choice(&team.to_uppercase()), Some(team.clone()));
        assert_eq!(bots.choice("Random"), Some(RANDOM.into()));
        assert_eq!(bots.choice("nobody"), None);
        let (before, rest) = DEFAULT.split_once("[bots]").unwrap();
        let (_, after) = rest.split_once("[paths]").unwrap();
        let old: Config = toml::from_str(&format!("{before}[paths]{after}")).unwrap();
        assert_eq!(old.bots.choice(&old.bots.opponent), Some(MINE.into()));
        assert_eq!(old.bots.choice(RANDOM), None);
    }

    #[test]
    fn a_friend_address_is_checked_and_old_configs_still_load() {
        let joined = DEFAULT.replace("join = \"\"", "join = \"100.64.0.7\"");
        let c: Config = toml::from_str(&joined).unwrap();
        assert_eq!(c.friends.join, Some(Ipv4Addr::new(100, 64, 0, 7)));
        let wrong = DEFAULT.replace("join = \"\"", "join = \"my friend\"");
        assert!(toml::from_str::<Config>(&wrong).is_err());
        let (before, rest) = DEFAULT.split_once("[friends]").unwrap();
        let (_, after) = rest.split_once("[paths]").unwrap();
        let old: Config = toml::from_str(&format!("{before}[paths]{after}")).unwrap();
        assert_eq!(old.friends.relay_ports, Friends::default().relay_ports);
    }
}
