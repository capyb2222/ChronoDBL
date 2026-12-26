use crate::data::cat;
use crate::data::master::{BoostBase, Master};
use crate::data::player::{MAX_SHARD, MAX_ZENKAI, Player};
use crate::rules::{NOT_ENOUGH, REFUSED};
use rand::Rng;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const MAX_LEVEL: usize = 5000;
const SURE: u32 = 100;

type Outcome = Result<Value, i16>;

fn int(v: &Value) -> i64 {
    v.as_i64().unwrap_or(-1)
}

pub fn level_at(curve: &[i64], exp: i64) -> usize {
    curve
        .partition_point(|need| *need <= exp)
        .clamp(1, MAX_LEVEL)
}

pub fn train(p: &mut Player, master: &Master, req: &Value) -> Outcome {
    let id = int(&req["trainingCharacterId"]) as i32;
    let rarity = master.characters.get(&id).ok_or(REFUSED)?.rarity;
    let curve = master.exp.get(&rarity).ok_or(REFUSED)?;
    let unit = p.units.get(&id).ok_or(REFUSED)?;
    let cap = curve[MAX_LEVEL.min(curve.len()) - 1];
    if unit.exp >= cap {
        return Err(REFUSED);
    }
    let mut used: BTreeMap<i32, i64> = BTreeMap::new();
    for i in req["useItems"].as_array().into_iter().flatten() {
        let n = int(&i["itemNum"]);
        if n < 1 {
            return Err(REFUSED);
        }
        *used.entry(int(&i["itemId"]) as i32).or_default() += n;
    }
    let mut gained = 0;
    for (item, n) in &used {
        let exp = master.training.get(item).copied().filter(|e| *e > 0);
        gained += exp.ok_or(REFUSED)? * n;
        if p.count(cat::TRAINING, *item) < *n {
            return Err(NOT_ENOUGH);
        }
    }
    if gained == 0 {
        return Err(REFUSED);
    }
    let consumed: Vec<Value> = used
        .iter()
        .map(|(item, n)| {
            json!({
                "insId": 0,
                "itemType": cat::TRAINING,
                "itemId": item,
                "itemNum": p.add_item(cat::TRAINING, *item, -n),
                "itemVar": -n,
                "realVar": -n,
            })
        })
        .collect();
    let unit = p.units.get_mut(&id).ok_or(REFUSED)?;
    let before = unit.exp;
    unit.exp = (before + gained).min(cap);
    let level = level_at(curve, unit.exp);
    unit.level = level as i32;
    let next = curve[level.min(MAX_LEVEL - 1).min(curve.len() - 1)];
    let info = json!({
        "characterId": id,
        "exp": unit.exp - before,
        "afterLevel": level,
        "afterExp": unit.exp,
        "afterNextLevelExp": (next - unit.exp).max(0),
    });
    p.bump(cat::CREATE_UNIT);
    Ok(json!({
        "userDataVersion": p.versions_json(Some(&p.touched)),
        "info": info,
        "consumeItem": consumed,
    }))
}

pub fn set_level(p: &mut Player, master: &Master, level: usize) {
    let level = level.clamp(1, MAX_LEVEL);
    for (id, u) in &mut p.units {
        let curve = master
            .characters
            .get(id)
            .and_then(|c| master.exp.get(&c.rarity));
        if let Some(exp) = curve.and_then(|c| c.get(level - 1)) {
            u.level = level as i32;
            u.exp = *exp;
        }
    }
    p.bump(cat::CREATE_UNIT);
}

pub fn max_unit(p: &mut Player, master: &Master, id: i32) -> bool {
    let curve = master
        .characters
        .get(&id)
        .and_then(|c| master.exp.get(&c.rarity));
    let Some(exp) = curve.and_then(|c| c.get(MAX_LEVEL - 1)) else {
        return false;
    };
    p.add_unit(id);
    let top = master
        .boost_bases
        .values()
        .map(|b| b.max)
        .max()
        .unwrap_or(1);
    let tables = master.boost_tables.get(&id).copied().unwrap_or([-1; 3]);
    if let Some(u) = p.units.get_mut(&id) {
        u.level = MAX_LEVEL as i32;
        u.exp = *exp;
        for (a, t) in u.arts.iter_mut().zip(tables) {
            if master.boost_costs.contains_key(&(t, top)) {
                *a = top;
            }
        }
    }
    p.bump(cat::CREATE_UNIT);
    p.add_item(cat::SHARD, id, (MAX_SHARD - p.count(cat::SHARD, id)).max(0));
    true
}

pub fn max_zenkai(p: &mut Player, master: &Master, id: i32) -> bool {
    if !master.zenkai(id) || !p.units.contains_key(&id) {
        return false;
    }
    let missing = MAX_ZENKAI - p.count(cat::ZENKAI_SHARD, id);
    p.add_item(cat::ZENKAI_SHARD, id, missing.max(0));
    true
}

fn target(base: &BoostBase, level: i32) -> i32 {
    (level + base.value).min(base.max)
}

fn price(master: &Master, table: i32, from: i32, to: i32) -> BTreeMap<(i16, i32), i64> {
    let mut out = BTreeMap::new();
    for level in from + 1..=to {
        for (kind, id, n) in master
            .boost_costs
            .get(&(table, level))
            .into_iter()
            .flatten()
        {
            *out.entry((*kind, *id)).or_default() += *n as i64;
        }
    }
    out
}

pub fn boost(p: &mut Player, master: &Master, req: &Value, rng: &mut impl Rng) -> Outcome {
    let id = int(&req["characterId"]) as i32;
    let kind = int(&req["boostType"]) as usize;
    let item = int(&req["consumeBaseItemId"]) as i32;
    let tries = int(&req["consumeItemNum"]);
    let base = master.boost_bases.get(&item).ok_or(REFUSED)?;
    let tables = master.boost_tables.get(&id).ok_or(REFUSED)?;
    let table = *tables.get(kind).ok_or(REFUSED)?;
    let start = p.units.get(&id).ok_or(REFUSED)?.arts[kind];
    if tries < 1 || start < base.min || start >= base.max {
        return Err(REFUSED);
    }
    let mut level = start;
    let mut results = Vec::new();
    let mut spent: BTreeMap<(i16, i32), i64> = BTreeMap::new();
    for _ in 0..tries {
        if level >= base.max {
            break;
        }
        let to = target(base, level);
        let mut bill = price(master, table, level, to);
        *bill.entry((cat::BOOST_BASE, item)).or_default() += 1;
        let short = bill
            .iter()
            .any(|(k, n)| p.count(k.0, k.1) < spent.get(k).copied().unwrap_or(0) + n);
        if short {
            break;
        }
        let ok = base.rate >= SURE || rng.random_range(0..SURE) < base.rate;
        for (k, n) in bill {
            if ok || matches!(k.0, cat::ZENY | cat::BOOST_BASE) {
                *spent.entry(k).or_default() += n;
            }
        }
        results.push(ok as u8);
        if ok {
            level = to;
        }
    }
    if results.is_empty() {
        return Err(NOT_ENOUGH);
    }
    let mut left = Vec::new();
    for ((k, i), n) in &spent {
        let total = p.add_item(*k, *i, -n);
        if *k != cat::ZENY {
            left.push(json!({"itemType": k, "itemId": i, "itemNum": total}));
        }
    }
    if let Some(u) = p.units.get_mut(&id) {
        u.arts[kind] = level;
    }
    p.bump(cat::CREATE_UNIT);
    Ok(json!({
        "boostResultStatus": 0,
        "boostResultList": results,
        "currentBoostValue": level,
        "currentZeny": p.zeny,
        "consumeItemList": left,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::master::SAMPLE as MASTER;
    use rand::SeedableRng;
    use rand::rngs::StdRng;

    fn player() -> Player {
        let mut p = Player::sample();
        p.add_unit(0);
        p
    }

    #[test]
    fn training_levels_up_and_stops_at_the_cap() {
        let mut p = player();
        p.add_item(cat::TRAINING, 11, 5);
        let req = |n| json!({"trainingCharacterId": 0, "useItems": [{"itemId": 11, "itemNum": n}]});
        let r = train(&mut p, &MASTER, &req(1)).unwrap();
        let u = p.units[&0].clone();
        assert_eq!(u.exp, 11_000_000);
        assert!(u.level > 3000 && u.level < MAX_LEVEL as i32);
        assert_eq!(r["info"]["afterLevel"], u.level);
        assert_eq!(r["consumeItem"][0]["itemNum"], 4);
        crate::proto::pb_encode("APIProto.ExecuteTrainingMessage", &r).unwrap();
        assert_eq!(p.count(cat::TRAINING, 11), 4);
        assert_eq!(train(&mut p, &MASTER, &req(5)), Err(NOT_ENOUGH));
        assert_eq!(p.count(cat::TRAINING, 11), 4);
        train(&mut p, &MASTER, &req(4)).unwrap();
        assert_eq!(p.units[&0].level, MAX_LEVEL as i32);
        assert_eq!(
            p.units[&0].exp,
            MASTER.exp[&MASTER.characters[&0].rarity][MAX_LEVEL - 1]
        );
        p.add_item(cat::TRAINING, 11, 1);
        assert_eq!(train(&mut p, &MASTER, &req(1)), Err(REFUSED));
        assert_eq!(p.count(cat::TRAINING, 11), 1);
    }

    #[test]
    fn admin_levels_match_the_exp_table() {
        let mut p = player();
        for n in [1, 777, 5000, 9999] {
            set_level(&mut p, &MASTER, n);
            for (id, u) in &p.units {
                let curve = &MASTER.exp[&MASTER.characters[id].rarity];
                assert_eq!(level_at(curve, u.exp), n.min(MAX_LEVEL));
                assert_eq!(u.level as usize, n.min(MAX_LEVEL));
            }
        }
    }

    #[test]
    fn max_fills_one_unit_and_leaves_the_others_alone() {
        let mut p = player();
        let others: Vec<_> = p
            .units
            .iter()
            .map(|(k, u)| (*k, u.level))
            .filter(|k| k.0 != 482)
            .collect();
        assert!(max_unit(&mut p, &MASTER, 482));
        assert_eq!((p.units[&482].level, p.units[&482].arts), (5000, [99; 3]));
        assert_eq!(
            (p.count(cat::SHARD, 482), p.count(cat::ZENKAI_SHARD, 482)),
            (9999, 0)
        );
        assert!(others.iter().all(|(k, l)| p.units[k].level == *l));
        assert!(!max_unit(&mut p, &MASTER, -5));
    }

    #[test]
    fn zenkai_gives_nothing_else_and_only_to_owned_units() {
        let mut p = Player::sample();
        let mut able = MASTER
            .playable()
            .map(|c| c.id)
            .filter(|i| MASTER.zenkai(*i));
        let (id, other) = (able.next().unwrap(), able.next().unwrap());
        p.add_unit(id);
        p.add_item(cat::SHARD, id, 100);
        assert!(max_zenkai(&mut p, &MASTER, id));
        assert!(max_zenkai(&mut p, &MASTER, id));
        assert_eq!(p.count(cat::ZENKAI_SHARD, id), MAX_ZENKAI);
        assert_eq!(p.count(cat::SHARD, id), 100);
        assert_eq!((p.units[&id].level, p.units[&id].arts), (1, [1; 3]));
        assert!(!max_zenkai(&mut p, &MASTER, other));
        assert!(!p.units.contains_key(&other));
        assert!(!max_zenkai(&mut p, &MASTER, 9000));
    }

    #[test]
    fn every_playable_unit_can_be_maxed() {
        let mut p = player();
        for c in MASTER.find("") {
            assert!(max_unit(&mut p, &MASTER, c.id), "{}", c.asset);
            assert_eq!(p.units[&c.id].arts, [99; 3], "{}", c.asset);
        }
        assert!(p.units.len() > 600);
        assert_eq!(MASTER.find("dbl102-04u")[0].id, 756);
    }

    #[test]
    fn boosting_charges_the_table_and_never_overspends() {
        let mut rng = StdRng::seed_from_u64(3);
        let mut p = player();
        let req = |item, n| json!({"characterId": 0, "consumeBaseItemId": item, "consumeItemNum": n, "boostType": 1});
        p.add_item(cat::BOOST_BASE, 1000, 1);
        assert_eq!(
            boost(&mut p, &MASTER, &req(1000, 1), &mut rng),
            Err(NOT_ENOUGH)
        );
        for ((k, i), n) in price(&MASTER, MASTER.boost_tables[&0][1], 1, 99) {
            p.add_item(k, i, n);
        }
        let r = boost(&mut p, &MASTER, &req(1000, 1), &mut rng).unwrap();
        assert_eq!(r["currentBoostValue"], 99);
        assert_eq!(p.units[&0].arts, [1, 99, 1]);
        assert_eq!(p.zeny, 10_000_000);
        assert!(p.items.values().flat_map(|m| m.values()).all(|n| *n >= 0));
        assert_eq!(
            boost(&mut p, &MASTER, &req(1000, 1), &mut rng),
            Err(REFUSED)
        );
    }

    #[test]
    fn a_failed_boost_only_costs_the_core_and_zeny() {
        let mut p = player();
        p.zeny = i64::MAX / 2;
        let table = MASTER.boost_tables[&0][0];
        for ((k, i), n) in price(&MASTER, table, 1, 30) {
            if k != cat::ZENY {
                p.add_item(k, i, n);
            }
        }
        p.add_item(cat::BOOST_BASE, 1, 500);
        let req = json!({"characterId": 0, "consumeBaseItemId": 1, "consumeItemNum": 500, "boostType": 0});
        let r = boost(&mut p, &MASTER, &req, &mut StdRng::seed_from_u64(5)).unwrap();
        let tries = r["boostResultList"].as_array().unwrap().len() as i64;
        assert_eq!(r["currentBoostValue"], 30);
        assert!(tries > 29);
        assert_eq!(p.count(cat::BOOST_BASE, 1), 500 - tries);
        for ((k, i), _) in price(&MASTER, table, 1, 30) {
            assert!(k == cat::ZENY || p.count(k, i) == Player::sample().count(k, i));
        }
    }
}
