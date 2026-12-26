use crate::clock::now_ms;
use crate::config::NewPlayer;
use crate::data::cat;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub const CONVERTED: i16 = 11008;
pub const SUPPORT_SLOTS: usize = 6;
pub const NO_SUPPORT: i32 = -1;
const PARTIES: i32 = 7;
const FRIEND_CODE: usize = 8;
const STARTER_SHARDS: i64 = 100;
const STARTER_ITEMS: [(i16, i32, i64); 7] = [
    (cat::SOUL, 10040, 3),
    (cat::SOUL, 10041, 2),
    (cat::TRAINING, 0, 20),
    (cat::TRAINING, 1, 10),
    (cat::SKIP_TICKET, 0, 100),
    (cat::AVATAR_COSTUME, 0, 1),
    (cat::AVATAR_ACCESSORY, 0, 1),
];
pub const MAX_SHARD: i64 = 9999;
pub const MAX_ZENKAI: i64 = 7000;
const ALWAYS_BOTS: &str = "-1000000000";

fn no_theme() -> i32 {
    -1
}

fn no_supports() -> Vec<i32> {
    vec![NO_SUPPORT; SUPPORT_SLOTS]
}

pub fn default_kv(key: &str) -> Option<String> {
    Some(match key {
        "tutorial_first" => "18".into(),
        "tutorial_end_flag" | "tutorial_end_flag1" | "introduction_end_flag" => "1".repeat(100),
        "game_mode_convert_version" => "3".into(),
        "capy_status" => "0".into(),
        "traning_match_count" => ALWAYS_BOTS.into(),
        _ => return None,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Unit {
    pub level: i32,
    pub exp: i64,
    pub arts: [i32; 3],
    pub created: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Support {
    pub visual: i32,
    pub created: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Equip {
    pub id: i32,
    pub locked: bool,
    pub slots: [[i32; 6]; 3],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Party {
    pub id: i32,
    pub name: String,
    pub members: Vec<i32>,
    pub equips: Vec<Vec<i64>>,
    #[serde(default = "no_theme")]
    pub theme: i32,
    #[serde(default = "no_supports")]
    pub supports: Vec<i32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Player {
    pub uid: i64,
    pub guid: String,
    pub name: String,
    pub zeny: i64,
    pub free_stone: i64,
    pub paid_stone: i64,
    pub units: BTreeMap<i32, Unit>,
    pub items: BTreeMap<i16, BTreeMap<i32, i64>>,
    pub kvs: BTreeMap<String, String>,
    pub parties: Vec<Party>,
    pub main_party: i32,
    pub favorite: i32,
    pub draws: BTreeMap<i32, i32>,
    pub steps: BTreeMap<i32, i16>,
    #[serde(default)]
    pub history: Vec<Value>,
    #[serde(default)]
    pub pity: BTreeMap<i32, i32>,
    #[serde(default)]
    pub equips: BTreeMap<i64, Equip>,
    #[serde(default)]
    pub plans: BTreeMap<i32, i64>,
    #[serde(default)]
    pub supports: BTreeMap<i32, Support>,
    #[serde(default)]
    pub favorite_support: Option<i32>,
    #[serde(default)]
    pub friends: BTreeSet<i64>,
    #[serde(default)]
    pub friend_requests: BTreeSet<i64>,
    #[serde(default)]
    pub remote: bool,
    pub last_day: i64,
    #[serde(default)]
    pub last_seen: i64,
    pub login_count: i32,
    pub versions: BTreeMap<i16, i32>,
    #[serde(skip)]
    pub touched: BTreeSet<i16>,
    #[serde(skip)]
    pub stale: BTreeSet<i16>,
    #[serde(skip)]
    pub battle_party: Option<i32>,
}

pub fn big_endian(n: i64) -> Vec<u8> {
    match i32::try_from(n) {
        Ok(v) => v.to_be_bytes().to_vec(),
        Err(_) => n.to_be_bytes().to_vec(),
    }
}

pub fn item_ins(kind: i16, id: i32, total: i64, delta: i64) -> Value {
    let clamp = |n: i64| n.clamp(i32::MIN as i64, i32::MAX as i64);
    json!({
        "insId": 0,
        "itemType": kind,
        "itemId": id,
        "itemNum": big_endian(total),
        "itemVar": clamp(delta),
        "realVar": clamp(delta),
    })
}

impl Player {
    pub fn create(guid: &str, uid: i64, new: &NewPlayer) -> Self {
        let starter = new.character;
        let mut p = Player {
            uid,
            guid: guid.to_string(),
            name: new.name.clone(),
            zeny: new.zeny,
            free_stone: new.chrono_crystals,
            favorite: starter,
            ..Default::default()
        };
        p.add_unit(starter);
        p.add_item(cat::SHARD, starter, STARTER_SHARDS);
        for (kind, id, n) in STARTER_ITEMS {
            p.add_item(kind, id, n);
        }
        for id in 0..PARTIES {
            p.parties.push(Party {
                id,
                name: format!("Party{}", id + 1),
                members: vec![starter, -1, -1, -1, -1, -1],
                equips: vec![vec![-1; 3]; 6],
                theme: no_theme(),
                supports: no_supports(),
            });
        }
        for c in cat::VERSIONED {
            p.bump(c);
        }
        p.touched.clear();
        p
    }

    pub fn repair(&mut self) {
        self.parties.truncate(PARTIES as usize);
        self.main_party = self.main_party.min(PARTIES - 1);
        self.pity.values_mut().for_each(|n| *n = (*n).max(0));
    }

    pub fn friend_code(&self) -> String {
        let digits = 10i64.pow(FRIEND_CODE as u32);
        format!("{:0FRIEND_CODE$}", self.uid % digits)
    }

    pub fn old_friend_code(&self) -> String {
        self.uid.to_string().chars().take(FRIEND_CODE).collect()
    }

    pub fn created(&self) -> i64 {
        self.units.values().map(|u| u.created).min().unwrap_or(0)
    }

    pub fn kv(&self, key: &str) -> Option<String> {
        self.kvs.get(key).cloned().or_else(|| default_kv(key))
    }

    pub fn bump(&mut self, category: i16) {
        let now = (now_ms() / 1000) as i32;
        let v = self.versions.entry(category).or_insert(0);
        *v = now.max(*v + 1);
        self.touched.insert(category);
    }

    pub fn add_unit(&mut self, id: i32) -> bool {
        if self.units.contains_key(&id) {
            return false;
        }
        self.units.insert(
            id,
            Unit {
                level: 1,
                exp: 0,
                arts: [1, 1, 1],
                created: now_ms(),
            },
        );
        self.bump(cat::CREATE_UNIT);
        true
    }

    pub fn count(&self, kind: i16, id: i32) -> i64 {
        match kind {
            cat::STONE => self.free_stone + self.paid_stone,
            cat::ZENY => self.zeny,
            _ => self
                .items
                .get(&kind)
                .and_then(|m| m.get(&id))
                .copied()
                .unwrap_or(0),
        }
    }

    pub fn add_item(&mut self, kind: i16, id: i32, n: i64) -> i64 {
        match kind {
            cat::STONE => self.free_stone += n,
            cat::ZENY => self.zeny += n,
            _ => {
                *self.items.entry(kind).or_default().entry(id).or_insert(0) += n;
                self.bump(kind);
            }
        }
        self.count(kind, id)
    }

    pub fn consume(&mut self, kind: i16, id: i32, n: i64) -> Option<i64> {
        if self.count(kind, id) < n {
            return None;
        }
        if kind == cat::STONE {
            let free = n.min(self.free_stone);
            self.free_stone -= free;
            self.paid_stone -= n - free;
            return Some(self.count(kind, id));
        }
        Some(self.add_item(kind, id, -n))
    }

    pub fn grant(&mut self, kind: i16, id: i32, n: i64) -> Value {
        let mut ins = Vec::new();
        if kind == cat::SHARD && self.add_unit(id) {
            ins.push(item_ins(cat::CREATE_UNIT, id, 1, 1));
        }
        let total = self.add_item(kind, id, n);
        ins.push(item_ins(kind, id, total, n));
        json!({
            "resultCode": 0,
            "item": {"categoryId": kind, "itemId": id, "itemCount": n},
            "itemInsList": ins,
        })
    }

    pub fn grant_capped(&mut self, kind: i16, id: i32, n: i64, medal: i32, rate: i64) -> Value {
        let cap = match kind {
            cat::SHARD => MAX_SHARD,
            cat::ZENKAI_SHARD => MAX_ZENKAI,
            _ => return self.grant(kind, id, n),
        };
        let fit = n.min((cap - self.count(kind, id)).max(0));
        if fit == n {
            return self.grant(kind, id, n);
        }
        let total = self.add_item(kind, id, fit);
        let mut shard = item_ins(kind, id, total, n);
        shard["realVar"] = fit.into();
        let mut ins = vec![shard];
        let medals = (n - fit) * rate;
        if medals > 0 {
            let total = self.add_item(cat::MEDAL, medal, medals);
            ins.push(item_ins(cat::MEDAL, medal, total, medals));
        }
        json!({
            "resultCode": CONVERTED,
            "item": {"categoryId": kind, "itemId": id, "itemCount": n},
            "itemInsList": ins,
        })
    }

    pub fn changed_outside_the_game(&mut self) {
        self.stale.append(&mut self.touched);
    }

    pub fn versions_json(&self, only: Option<&BTreeSet<i16>>) -> Vec<Value> {
        self.versions
            .iter()
            .filter(|(c, _)| only.is_none_or(|o| o.contains(c) && !self.stale.contains(c)))
            .map(|(c, v)| json!({"categoryId": c, "dataVersionNum": v}))
            .collect()
    }
}

#[cfg(test)]
impl Player {
    pub fn sample() -> Self {
        Self::create("t", 1, &crate::config::Config::sample().new_player)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn console_changes_stay_hidden_until_the_game_reloads_them() {
        let mut p = Player::sample();
        p.add_item(cat::GASHA_TICKET, 1, 5);
        p.changed_outside_the_game();
        p.add_item(cat::GASHA_TICKET, 1, -1);
        p.add_item(cat::SHARD, 1, 10);
        let told = p.versions_json(Some(&p.touched));
        assert_eq!(told.len(), 1);
        assert_eq!(told[0]["categoryId"], cat::SHARD);
        assert!(
            p.versions_json(None)
                .iter()
                .any(|v| v["categoryId"] == cat::GASHA_TICKET)
        );
    }

    #[test]
    fn counts_are_big_endian() {
        assert_eq!(big_endian(1), [0, 0, 0, 1]);
        assert_eq!(big_endian(1 << 32), [0, 0, 0, 1, 0, 0, 0, 0]);
    }

    #[test]
    fn stones_spend_free_first_and_never_go_negative() {
        let mut p = Player::sample();
        p.free_stone = 30;
        p.paid_stone = 50;
        assert_eq!(p.consume(cat::STONE, 0, 100), None);
        assert_eq!(p.consume(cat::STONE, 0, 40), Some(40));
        assert_eq!((p.free_stone, p.paid_stone), (0, 40));
    }

    #[test]
    fn z_power_over_the_limit_becomes_medals() {
        let mut p = Player::sample();
        p.grant(cat::SHARD, 12, 9000);
        assert_eq!(p.grant_capped(cat::SHARD, 12, 600, 20, 1)["resultCode"], 0);
        let part = p.grant_capped(cat::SHARD, 12, 600, 20, 1);
        assert_eq!(part["resultCode"], CONVERTED);
        assert_eq!(part["itemInsList"][0]["realVar"], 399);
        assert_eq!(part["itemInsList"][1]["itemVar"], 201);
        assert_eq!(
            (p.count(cat::SHARD, 12), p.count(cat::MEDAL, 20)),
            (MAX_SHARD, 201)
        );
        p.grant_capped(cat::SHARD, 12, 600, 20, 1);
        assert_eq!(
            (p.count(cat::SHARD, 12), p.count(cat::MEDAL, 20)),
            (MAX_SHARD, 801)
        );
        p.grant_capped(cat::SHARD, 12, 600, 20, 0);
        assert_eq!(p.count(cat::MEDAL, 20), 801);
    }

    #[test]
    fn first_copy_unlocks_the_character() {
        let mut p = Player::sample();
        assert_eq!(
            p.grant(cat::SHARD, 12, 600)["itemInsList"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        let again = p.grant(cat::SHARD, 12, 600);
        assert_eq!(again["itemInsList"].as_array().unwrap().len(), 1);
        assert_eq!(p.count(cat::SHARD, 12), 1200);
    }
}
