use crate::data::cat;
use crate::data::text::{self, Texts};
use anyhow::{Context, Result};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use time::macros::format_description;
use time::{OffsetDateTime, PrimitiveDateTime};

pub const VERSION: &str = "version.txt";
pub const TABLES: [&str; 23] = [
    "arts_boost_cost_table",
    "character_property_master",
    "character_spec_master",
    "equipment_ability_table",
    "exp_master",
    "gasha_pack",
    "gasha_reward",
    "gasha_series",
    "gasha_table",
    "gasha_table_item",
    "item_arts_boost_base",
    "item_awaken_shard",
    "item_equipment",
    "item_gasha_ticket",
    "item_shard",
    "item_support_shard",
    "item_training",
    "common_setting",
    "pvp3win_season",
    "rating_battle_season",
    "shard_master",
    "support_base_master",
    "support_shard_master",
];
const PITY_TAGS: [&str; 2] = ["Gas_txtobj_UL", "Gas_txtobj_LR"];
const FEATURED: i16 = 2;
const ULTRA: i16 = 3;

#[derive(Debug, Clone, Deserialize)]
pub struct Series {
    #[serde(rename = "gasha_series_id_")]
    pub id: i32,
    #[serde(rename = "gasha_type_id_")]
    pub kind: i16,
    #[serde(rename = "stepup_gasha_flag_")]
    pub step_up: i16,
    #[serde(rename = "return_to_head_flag_")]
    pub return_to: i16,
    #[serde(rename = "reset_mode_")]
    pub reset_mode: i16,
    #[serde(rename = "start_dash_gasha_flag_")]
    pub start_dash: i16,
    #[serde(rename = "start_dash_expire_days_")]
    pub start_dash_days: i64,
    #[serde(rename = "status_max_flag_")]
    pub status_max: i16,
    #[serde(rename = "convert_medal_id_")]
    pub medal: i32,
    #[serde(rename = "gasha_series_name_id_")]
    name_id: i32,
    #[serde(skip)]
    pub name: String,
    #[serde(rename = "begin_date_")]
    begin: String,
    #[serde(rename = "end_date_")]
    end: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Pack {
    #[serde(rename = "sale_creative_image_id_")]
    sale: String,
    #[serde(rename = "gasha_pack_id_")]
    pub id: i32,
    #[serde(rename = "gasha_series_id_")]
    pub series: i32,
    #[serde(rename = "step_number_")]
    pub step: i16,
    #[serde(rename = "draw_limit_")]
    pub draw_limit: i16,
    #[serde(rename = "consume_item_type_")]
    pub cost_type: i16,
    #[serde(rename = "consume_item_id_")]
    pub cost_id: i32,
    #[serde(rename = "consume_item_num_")]
    pub cost: i32,
    #[serde(rename = "reward_pack_id_")]
    pub reward_pack: i32,
    #[serde(rename = "begin_date_")]
    begin: String,
    #[serde(rename = "end_date_")]
    end: String,
}

#[derive(Debug, Clone, Deserialize)]
struct TableRow {
    #[serde(rename = "gasha_table_id_")]
    id: i32,
    #[serde(rename = "gasha_pack_id_")]
    pack: i32,
    #[serde(rename = "lottery_num_")]
    draws: i16,
}

#[derive(Debug, Clone, Deserialize)]
struct EntryRow {
    #[serde(rename = "gasha_table_id_")]
    table: i32,
    #[serde(flatten)]
    entry: Entry,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Entry {
    #[serde(rename = "weight_")]
    pub weight: u32,
    #[serde(rename = "item_type_")]
    pub kind: i16,
    #[serde(rename = "item_id_")]
    pub id: i32,
    #[serde(rename = "item_num_")]
    pub num: i32,
    #[serde(rename = "featured_flag_")]
    featured: i16,
}

#[derive(Debug, Clone)]
pub struct Table {
    pub draws: i16,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Bonus {
    #[serde(rename = "reward_pack_id_")]
    pack: i32,
    #[serde(rename = "item_type_")]
    pub kind: i16,
    #[serde(rename = "item_id_")]
    pub id: i32,
    #[serde(rename = "item_num_")]
    pub num: i32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Character {
    #[serde(rename = "character_id_")]
    pub id: i32,
    #[serde(rename = "character_rarity_")]
    pub rarity: i16,
    #[serde(rename = "character_card_number_")]
    pub card: String,
    #[serde(rename = "character_asset_name_")]
    pub asset: String,
    #[serde(rename = "character_standard_name_id_")]
    name_id: i32,
    #[serde(rename = "character_status_name_id_")]
    form_id: i32,
    #[serde(rename = "legends_limited_flag_")]
    limited: i16,
    #[serde(skip)]
    pub name: String,
    #[serde(rename = "character_release_flag_")]
    release: i16,
    #[serde(rename = "character_disable_flag_")]
    disabled: i16,
}

impl Character {
    pub fn playable(&self) -> bool {
        self.release == 1 && self.disabled == 0 && self.card.starts_with("DBL")
    }

    pub fn rank(&self) -> &'static str {
        match self.rarity {
            0 => "HERO",
            1 => "EXTREME",
            2 if self.limited == 1 => "LEGENDS LIMITED",
            2 => "SPARKING",
            3 => "ULTRA",
            _ => "LEGEND",
        }
    }

    fn matches(&self, query: &str) -> bool {
        text::matches(
            &format!("{} {} {}", self.name, self.card, self.rank()),
            query,
        )
    }
}

#[derive(Debug, Clone, Deserialize)]
struct ExpRow {
    #[serde(rename = "rarity_")]
    rarity: i16,
    #[serde(rename = "chara_level_")]
    level: i32,
    #[serde(rename = "exp_num_")]
    exp: i64,
}

#[derive(Debug, Clone, Deserialize)]
struct ShardRow {
    #[serde(rename = "item_id_")]
    id: i32,
    #[serde(rename = "exchange_medal_")]
    rate: i64,
}

#[derive(Debug, Clone, Deserialize)]
struct StarRow {
    #[serde(rename = "rarity_")]
    rarity: i16,
    #[serde(rename = "chara_rank_")]
    rank: u8,
    #[serde(rename = "shard_num_")]
    power: i64,
    #[serde(rename = "awaken_shard_num_")]
    zenkai: i64,
}

#[derive(Debug, Clone, Deserialize)]
struct TrainingRow {
    #[serde(rename = "item_id_")]
    id: i32,
    #[serde(rename = "training_exp_")]
    exp: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BoostBase {
    #[serde(rename = "item_id_")]
    id: i32,
    #[serde(rename = "success_rate_")]
    pub rate: u32,
    #[serde(rename = "use_arts_boost_limit_min_")]
    pub min: i32,
    #[serde(rename = "use_arts_boost_limit_max_")]
    pub max: i32,
    #[serde(rename = "arts_boost_value_")]
    pub value: i32,
}

#[derive(Debug, Clone, Deserialize)]
struct SpecRow {
    #[serde(rename = "character_id_")]
    id: i32,
    #[serde(rename = "strike_arts_boost_cost_table_id_")]
    strike: i32,
    #[serde(rename = "shot_arts_boost_cost_table_id_")]
    shot: i32,
    #[serde(rename = "special_arts_boost_cost_table_id_")]
    special: i32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Gear {
    #[serde(rename = "item_id_")]
    pub id: i32,
    #[serde(rename = "exchange_zeny_")]
    pub price: i64,
    #[serde(rename = "item_disable_flag_")]
    pub disabled: i16,
    #[serde(rename = "name_id_")]
    name_id: i32,
    #[serde(rename = "super_equipment_")]
    awakened: i16,
    #[serde(skip)]
    pub name: String,
    #[serde(rename = "slot1_ability_table_id_")]
    slot1: i32,
    #[serde(rename = "slot2_ability_table_id_")]
    slot2: i32,
    #[serde(rename = "slot3_ability_table_id_")]
    slot3: i32,
}

impl Gear {
    pub fn tables(&self) -> [i32; 3] {
        [self.slot1, self.slot2, self.slot3]
    }

    pub fn label(&self) -> String {
        match self.awakened {
            0 => self.name.clone(),
            _ => format!("{} (Awakened)", self.name),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct AbilityRow {
    #[serde(rename = "equipment_ability_id_")]
    pub ability: i32,
    #[serde(rename = "equipment_effect1_param_max_")]
    p1: i32,
    #[serde(rename = "equipment_effect2_param_max_")]
    p2: i32,
    #[serde(rename = "equipment_effect3_param_max_")]
    p3: i32,
    #[serde(rename = "equipment_effect4_param_max_")]
    p4: i32,
    #[serde(rename = "equipment_effect5_param_max_")]
    p5: i32,
}

impl AbilityRow {
    pub fn tops(&self) -> [i32; 5] {
        [self.p1, self.p2, self.p3, self.p4, self.p5]
    }
}

#[derive(Debug, Clone, Deserialize)]
struct AbilityTable {
    #[serde(rename = "equipment_ability_table_id_")]
    id: i32,
    #[serde(rename = "table_")]
    rows: Vec<AbilityRow>,
}

#[derive(Debug, Clone, Deserialize)]
struct TicketRow {
    #[serde(rename = "item_id_")]
    id: i32,
    #[serde(rename = "name_id_")]
    name_id: i32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Supporter {
    #[serde(rename = "support_id_")]
    pub id: i32,
    #[serde(rename = "support_card_number_")]
    pub card: String,
    #[serde(rename = "support_asset_name_")]
    asset: String,
    #[serde(rename = "support_name_id_")]
    name_id: i32,
    #[serde(rename = "support_status_name_id_")]
    form_id: i32,
    #[serde(rename = "show_flag_")]
    shown: i16,
    #[serde(rename = "begin_date_")]
    begin: String,
    #[serde(skip)]
    pub name: String,
}

impl Supporter {
    fn usable(&self, now: OffsetDateTime) -> bool {
        self.shown == 1 && parse_date(&self.begin).is_none_or(|begin| begin <= now)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct SupportItem {
    #[serde(rename = "item_id_")]
    pub id: i32,
    #[serde(rename = "support_id_")]
    pub support: i32,
    #[serde(rename = "visual_id_")]
    pub visual: i32,
    #[serde(rename = "num_limit_")]
    pub limit: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SupportLevel {
    #[serde(rename = "support_level_")]
    pub level: i32,
    #[serde(rename = "shard_num_")]
    pub copies: i64,
    #[serde(rename = "unlock_visual_")]
    pub visuals: i32,
}

#[derive(Debug, Clone, Deserialize)]
struct Setting {
    #[serde(rename = "keyname_")]
    key: String,
    #[serde(rename = "value_")]
    value: String,
}

#[derive(Debug, Clone, Deserialize)]
struct Season {
    #[serde(rename = "season_id_")]
    id: i32,
    #[serde(rename = "begin_date_")]
    begin: String,
    #[serde(rename = "end_date_")]
    end: String,
}

#[derive(Debug, Clone, Default)]
pub struct Seasons(Vec<Season>);

impl Seasons {
    pub fn current(&self, now: OffsetDateTime) -> i32 {
        let open = self.0.iter().find(|s| within(&s.begin, &s.end, now));
        open.or(self.0.last()).map_or(-1, |s| s.id)
    }
}

pub type Cost = (i16, i32, i32);

#[derive(Default)]
pub struct Master {
    pub tickets: HashMap<i32, String>,
    pub gear: BTreeMap<i32, Gear>,
    pub abilities: HashMap<i32, Vec<AbilityRow>>,
    pub exp: HashMap<i16, Vec<i64>>,
    pub training: HashMap<i32, i64>,
    pub medal_rates: HashMap<(i16, i32), i64>,
    pub boost_bases: HashMap<i32, BoostBase>,
    pub boost_tables: HashMap<i32, [i32; 3]>,
    pub boost_costs: HashMap<(i32, i32), Vec<Cost>>,
    pub series: BTreeMap<i32, Series>,
    pub packs: BTreeMap<i32, Pack>,
    pub tables: HashMap<i32, Vec<Table>>,
    pub bonuses: HashMap<i32, Vec<Bonus>>,
    pub characters: BTreeMap<i32, Character>,
    pub pity: BTreeMap<i32, Entry>,
    pub supporters: BTreeMap<i32, Supporter>,
    pub support_items: BTreeMap<i32, SupportItem>,
    pub support_levels: Vec<SupportLevel>,
    pub support_excess: (i32, i64),
    pub ranked: Seasons,
    pub three_wins: Seasons,
    stars: Vec<StarRow>,
}

fn rows<T: DeserializeOwned>(dir: &Path, name: &str) -> Result<Vec<T>> {
    let path = dir.join(format!("{name}.json"));
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("parsing {name}"))
}

pub fn parse_date(s: &str) -> Option<OffsetDateTime> {
    let clean = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let f = format_description!(
        "[year]/[month padding:none]/[day padding:none] [hour padding:none]:[minute]:[second]"
    );
    PrimitiveDateTime::parse(&clean, &f)
        .ok()
        .map(|d| d.assume_utc())
}

fn within(begin: &str, end: &str, now: OffsetDateTime) -> bool {
    parse_date(begin).is_none_or(|b| b <= now) && parse_date(end).is_none_or(|e| now < e)
}

impl Series {
    pub fn active(&self, now: OffsetDateTime) -> bool {
        within(&self.begin, &self.end, now)
    }
}

impl Pack {
    pub fn active(&self, now: OffsetDateTime) -> bool {
        within(&self.begin, &self.end, now)
    }
}

impl Master {
    pub fn open(dir: &Path, version: i32) -> Result<Option<Self>> {
        let current = std::fs::read_to_string(dir.join(VERSION))
            .map_or(true, |saved| saved.trim() == version.to_string());
        let complete = TABLES
            .iter()
            .all(|name| dir.join(format!("{name}.json")).exists());
        (current && complete).then(|| Self::load(dir)).transpose()
    }

    pub fn is_ready(&self) -> bool {
        !self.characters.is_empty()
    }

    fn load(dir: &Path) -> Result<Self> {
        let mut m = Master::default();
        let texts = Texts::load(&dir.join("texts.json"));
        let named = |table: &HashMap<i32, String>, key: i32, id: i32| {
            table
                .get(&key)
                .map_or_else(|| format!("#{id}"), |t| text::clean(t))
        };
        for t in rows::<TicketRow>(dir, "item_gasha_ticket")? {
            m.tickets
                .insert(t.id, named(&texts.tickets, t.name_id, t.id));
        }
        for mut s in rows::<Series>(dir, "gasha_series")? {
            s.name = named(&texts.banners, s.name_id, s.id);
            m.series.insert(s.id, s);
        }
        for p in rows::<Pack>(dir, "gasha_pack")? {
            m.packs.insert(p.id, p);
        }
        for mut c in rows::<Character>(dir, "character_property_master")? {
            let form = texts.forms.get(&c.form_id).map(|t| text::clean(t));
            let name = texts.characters.get(&c.name_id).map(|t| text::clean(t));
            c.name = match (form, name) {
                (Some(form), Some(name)) => format!("{form} {name}"),
                (_, Some(name)) => name,
                _ => c.asset.clone(),
            };
            m.characters.insert(c.id, c);
        }
        for mut g in rows::<Gear>(dir, "item_equipment")? {
            g.name = named(&texts.equips, g.name_id, g.id);
            m.gear.insert(g.id, g);
        }
        for mut s in rows::<Supporter>(dir, "support_base_master")? {
            let form = texts.support_forms.get(&s.form_id);
            let name = texts.supporters.get(&s.name_id);
            s.name = match (form, name) {
                (Some(form), Some(name)) => text::clean(&format!("{form} {name}")),
                (_, Some(name)) => text::clean(name),
                _ => s.asset.clone(),
            };
            m.supporters.insert(s.id, s);
        }
        for i in rows::<SupportItem>(dir, "item_support_shard")? {
            m.support_items.insert(i.id, i);
        }
        m.support_levels = rows(dir, "support_shard_master")?;
        m.support_levels.sort_by_key(|l| l.copies);
        for s in rows::<Setting>(dir, "common_setting")? {
            match s.key.as_str() {
                "exchange_support_item_id" => m.support_excess.0 = s.value.parse()?,
                "exchange_support_num" => m.support_excess.1 = s.value.parse()?,
                _ => {}
            }
        }
        m.ranked = Seasons(rows(dir, "rating_battle_season")?);
        m.three_wins = Seasons(rows(dir, "pvp3win_season")?);
        m.stars = rows(dir, "shard_master")?;
        for t in rows::<AbilityTable>(dir, "equipment_ability_table")? {
            m.abilities.insert(t.id, t.rows);
        }
        for b in rows::<Bonus>(dir, "gasha_reward")? {
            m.bonuses.entry(b.pack).or_default().push(b);
        }
        let mut entries: HashMap<i32, Vec<Entry>> = HashMap::new();
        for r in rows::<EntryRow>(dir, "gasha_table_item")? {
            entries.entry(r.table).or_default().push(r.entry);
        }
        for t in rows::<TableRow>(dir, "gasha_table")? {
            if let Some(e) = entries.get(&t.id) {
                m.tables.entry(t.pack).or_default().push(Table {
                    draws: t.draws,
                    entries: e.clone(),
                });
            }
        }
        let mut exp = rows::<ExpRow>(dir, "exp_master")?;
        exp.sort_by_key(|r| (r.rarity, r.level));
        for r in exp {
            m.exp.entry(r.rarity).or_default().push(r.exp);
        }
        for (kind, name) in [
            (cat::SHARD, "item_shard"),
            (cat::ZENKAI_SHARD, "item_awaken_shard"),
        ] {
            for r in rows::<ShardRow>(dir, name)? {
                m.medal_rates.insert((kind, r.id), r.rate);
            }
        }
        for r in rows::<TrainingRow>(dir, "item_training")? {
            m.training.insert(r.id, r.exp);
        }
        for b in rows::<BoostBase>(dir, "item_arts_boost_base")? {
            m.boost_bases.insert(b.id, b);
        }
        for s in rows::<SpecRow>(dir, "character_spec_master")? {
            m.boost_tables.insert(s.id, [s.strike, s.shot, s.special]);
        }
        for r in rows::<HashMap<String, i32>>(dir, "arts_boost_cost_table")? {
            let mut bill = vec![(cat::ZENY, 0, r["cost_zeny_"].max(0))];
            for i in 1..=4 {
                let n = r[&format!("cost_item{i}_num_")];
                if n > 0 {
                    let kind = r[&format!("cost_item{i}_category_")] as i16;
                    bill.push((kind, r[&format!("cost_item{i}_id_")], n));
                }
            }
            m.boost_costs
                .insert((r["arts_boost_cost_table_id_"], r["arts_boost_"]), bill);
        }
        m.pity = m
            .packs
            .values()
            .filter(|p| PITY_TAGS.iter().any(|t| p.sale.starts_with(t)))
            .filter_map(|p| Some((p.series, m.featured(p.id)?.clone())))
            .collect();
        Ok(m)
    }

    pub fn playable(&self) -> impl Iterator<Item = &Character> {
        self.characters.values().filter(|c| c.playable())
    }

    pub fn find(&self, query: &str) -> Vec<&Character> {
        let exact: Vec<_> = self
            .playable()
            .filter(|c| c.id.to_string() == query || c.card.eq_ignore_ascii_case(query))
            .collect();
        if !exact.is_empty() {
            return exact;
        }
        self.playable().filter(|c| c.matches(query)).collect()
    }

    pub fn card(&self, number: &str) -> Option<&Character> {
        self.playable()
            .find(|c| c.card.eq_ignore_ascii_case(number))
    }

    pub fn stars(&self, id: i32, power: i64) -> u8 {
        let rarity = self.characters.get(&id).map(|c| c.rarity);
        let rows = self.stars.iter().filter(|s| Some(s.rarity) == rarity);
        let reached = rows.filter(|s| s.power <= power);
        reached.map(|s| s.rank).max().unwrap_or(0)
    }

    pub fn awakening(&self, zenkai: i64) -> u8 {
        let rows = self.stars.iter().filter(|s| s.zenkai > 0);
        let reached = rows.filter(|s| s.zenkai <= zenkai);
        reached.map(|s| s.rank).max().unwrap_or(0)
    }

    pub fn usable_gear(&self) -> impl Iterator<Item = &Gear> {
        self.gear.values().filter(|g| g.disabled == 0)
    }

    pub fn gear_named(&self, name: &str) -> Vec<&Gear> {
        let want = text::fold(name);
        self.usable_gear()
            .filter(|g| text::fold(&g.name) == want)
            .collect()
    }

    pub fn find_gear(&self, query: &str) -> Vec<&Gear> {
        self.usable_gear()
            .filter(|g| text::matches(&g.name, query))
            .collect()
    }

    pub fn usable_supporters(&self, now: OffsetDateTime) -> impl Iterator<Item = &Supporter> {
        self.supporters.values().filter(move |s| s.usable(now))
    }

    pub fn find_supporters(&self, query: &str, now: OffsetDateTime) -> Vec<&Supporter> {
        let exact = |s: &&Supporter| {
            s.id.to_string() == query
                || s.card.eq_ignore_ascii_case(query)
                || text::fold(&s.name) == text::fold(query)
        };
        let one: Vec<_> = self.usable_supporters(now).filter(exact).collect();
        if !one.is_empty() {
            return one;
        }
        self.usable_supporters(now)
            .filter(|s| text::matches(&format!("{} {}", s.name, s.card), query))
            .collect()
    }

    pub fn support_item(&self, support: i32) -> Option<&SupportItem> {
        let mut items = self.support_items.values();
        items.find(|i| i.support == support && i.limit <= 0)
    }

    pub fn support_level(&self, copies: i64) -> Option<&SupportLevel> {
        let reached = self.support_levels.partition_point(|l| l.copies <= copies);
        self.support_levels.get(reached.checked_sub(1)?)
    }

    pub fn support_copies(&self) -> i64 {
        self.support_levels.last().map_or(0, |l| l.copies)
    }

    pub fn zenkai(&self, id: i32) -> bool {
        self.medal_rates.contains_key(&(cat::ZENKAI_SHARD, id))
    }

    fn featured(&self, pack: i32) -> Option<&Entry> {
        self.tables
            .get(&pack)?
            .iter()
            .flat_map(|t| &t.entries)
            .find(|e| {
                e.kind == cat::SHARD
                    && e.featured == FEATURED
                    && self
                        .characters
                        .get(&e.id)
                        .is_some_and(|c| c.rarity >= ULTRA)
            })
    }

    pub fn packs_of(&self, series: i32) -> impl Iterator<Item = &Pack> {
        self.packs.values().filter(move |p| p.series == series)
    }

    pub fn last_step(&self, series: i32) -> i16 {
        self.packs_of(series).map(|p| p.step).max().unwrap_or(-1)
    }
}

#[cfg(test)]
pub static SAMPLE: std::sync::LazyLock<Master> = std::sync::LazyLock::new(|| {
    Master::load(&crate::config::Config::sample().paths.master).unwrap()
});
