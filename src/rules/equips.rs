use crate::data::cat;
use crate::data::master::{AbilityRow, Gear, Master};
use crate::data::player::{Equip, Player};
use crate::rules::REFUSED;
use serde_json::{Value, json};

const RED_LAMP: i32 = 1;
const STORAGE_ITEM: i32 = 1;
const STORAGE_MAX: i64 = 999;
const STORAGE_BASE: i64 = 300;

fn options(rows: &[AbilityRow]) -> Vec<[i32; 6]> {
    let mut ids: Vec<i32> = Vec::new();
    for r in rows {
        if !ids.contains(&r.ability) {
            ids.push(r.ability);
        }
    }
    let single = ids.len() == rows.len();
    let best: Vec<[i32; 6]> = ids
        .iter()
        .map(|id| {
            let mut out = [*id, -1, -1, -1, -1, -1];
            for r in rows.iter().filter(|r| r.ability == *id) {
                for (o, top) in out[1..].iter_mut().zip(r.tops()) {
                    *o = top.max(*o);
                }
            }
            out
        })
        .collect();
    if single {
        return best.into_iter().max_by_key(|b| b[1]).into_iter().collect();
    }
    best
}

pub fn maxed(master: &Master, gear: &Gear) -> Vec<Equip> {
    let slots = gear.tables().map(|t| {
        master
            .abilities
            .get(&t)
            .map(|r| options(r))
            .unwrap_or_default()
    });
    let copies = slots.iter().map(Vec::len).max().unwrap_or(0).max(1);
    (0..copies)
        .map(|i| Equip {
            id: gear.id,
            locked: false,
            slots: slots.each_ref().map(|s| match s.len() {
                0 => [-1; 6],
                n => s[i % n],
            }),
        })
        .collect()
}

fn add(p: &mut Player, new: Vec<Equip>) -> Option<usize> {
    if p.equips.len() + new.len() > (STORAGE_BASE + STORAGE_MAX) as usize {
        return None;
    }
    let missing = STORAGE_MAX - p.count(cat::GENERAL, STORAGE_ITEM);
    if missing > 0 {
        p.add_item(cat::GENERAL, STORAGE_ITEM, missing);
    }
    let added = new.len();
    let next = p.equips.last_key_value().map_or(1, |(k, _)| k + 1);
    p.equips.extend((next..).zip(new));
    if added > 0 {
        p.bump(cat::EQUIPMENT);
    }
    Some(added)
}

pub fn give(p: &mut Player, master: &Master, gear: &[&Gear]) -> Option<usize> {
    add(p, gear.iter().flat_map(|g| maxed(master, g)).collect())
}

pub fn give_missing(p: &mut Player, master: &Master) -> Option<usize> {
    let have = |e: &Equip| {
        p.equips
            .values()
            .any(|o| o.id == e.id && o.slots == e.slots)
    };
    let new = master
        .usable_gear()
        .flat_map(|g| maxed(master, g))
        .filter(|e| !have(e))
        .collect();
    add(p, new)
}

pub fn wire(ins: i64, e: &Equip) -> Value {
    let mut out = json!({
        "equipmentInsId": ins,
        "equipmentId": e.id,
        "lockFlag": e.locked,
        "frameType": 0,
        "unlockedOnce": 1,
        "resetOnce": 0,
        "upgradedOnce": 0,
    });
    for (i, s) in e.slots.iter().enumerate() {
        let n = i + 1;
        out[format!("slot{n}AbilityId")] = s[0].into();
        out[format!("slot{n}AbilityLamp")] = if s[0] < 0 { 0 } else { RED_LAMP }.into();
        for (k, v) in s[1..].iter().enumerate() {
            out[format!("slot{n}Effect{}Param", k + 1)] = (*v).into();
        }
    }
    out
}

pub fn list(p: &Player) -> Value {
    p.equips.iter().map(|(i, e)| wire(*i, e)).collect()
}

fn ids(v: &Value) -> Vec<i64> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_i64)
        .collect()
}

pub fn by_id(p: &Player, req: &Value) -> Value {
    let found = ids(&req["equipmentInsIds"]);
    let items: Vec<Value> = found
        .iter()
        .filter_map(|i| Some(wire(*i, p.equips.get(i)?)))
        .collect();
    json!({"items": items})
}

pub fn lock(p: &mut Player, req: &Value) -> Result<Value, i16> {
    let ins = req["equipmentInsId"].as_i64().unwrap_or(-1);
    let e = p.equips.get_mut(&ins).ok_or(REFUSED)?;
    e.locked = req["lockFlag"].as_i64().unwrap_or(0) != 0;
    p.bump(cat::EQUIPMENT);
    Ok(json!({}))
}

pub fn sell(p: &mut Player, master: &Master, req: &Value) -> Result<Value, i16> {
    let mut sold = ids(&req["equipmentInsIds"]);
    sold.sort();
    sold.dedup();
    let free = |i: &i64| p.equips.get(i).is_some_and(|e| !e.locked);
    if sold.is_empty() || !sold.iter().all(free) {
        return Err(REFUSED);
    }
    let before = p.zeny;
    for i in &sold {
        if let Some(e) = p.equips.remove(i) {
            p.zeny += master.gear.get(&e.id).map_or(0, |g| g.price.max(0));
        }
    }
    for worn in p.parties.iter_mut().flat_map(|t| &mut t.equips).flatten() {
        if sold.contains(worn) {
            *worn = -1;
        }
    }
    p.bump(cat::EQUIPMENT);
    p.bump(cat::PARTY);
    Ok(json!({"currentZeny": p.zeny, "beforeZeny": before, "totalZeny": p.zeny - before}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::master::SAMPLE as MASTER;
    use crate::rules::party;
    use std::collections::BTreeSet;

    fn stocked() -> Player {
        let mut p = Player::sample();
        give_missing(&mut p, &MASTER).unwrap();
        p
    }

    #[test]
    fn every_equip_is_given_with_top_values_and_every_option() {
        let p = stocked();
        let have: BTreeSet<i32> = p.equips.values().map(|e| e.id).collect();
        assert_eq!(have.len(), 955);
        for g in MASTER.gear.values() {
            for (slot, t) in g.tables().into_iter().enumerate() {
                let Some(rows) = MASTER.abilities.get(&t) else {
                    continue;
                };
                let mine: Vec<_> = p
                    .equips
                    .values()
                    .filter(|e| e.id == g.id)
                    .map(|e| e.slots[slot])
                    .collect();
                for m in &mine {
                    let same = rows.iter().filter(|r| r.ability == m[0]);
                    let top = same.map(|r| r.tops()[0]).max().unwrap();
                    assert_eq!(m[1], top, "equip {} slot {slot}", g.id);
                }
                let all: BTreeSet<i32> = rows.iter().map(|r| r.ability).collect();
                if all.len() < rows.len() {
                    assert_eq!(mine.iter().map(|m| m[0]).collect::<BTreeSet<_>>(), all);
                }
            }
        }
    }

    #[test]
    fn giving_twice_adds_nothing() {
        let mut p = stocked();
        assert_eq!(give_missing(&mut p, &MASTER), Some(0));
    }

    #[test]
    fn a_named_equip_can_be_given_again_until_storage_is_full() {
        let mut p = stocked();
        let before = p.equips.len();
        let gear = MASTER.gear_named("outta the way!");
        assert_eq!(gear.len(), 2);
        let added = give(&mut p, &MASTER, &gear).unwrap();
        assert_eq!(p.equips.len(), before + added);
        while give(&mut p, &MASTER, &gear).is_some() {}
        assert!(p.equips.len() as i64 <= STORAGE_BASE + STORAGE_MAX);
    }

    #[test]
    fn equips_can_be_worn_once_per_party_and_only_when_owned() {
        let mut p = stocked();
        p.add_unit(1);
        let info = |a: i64, b: i64| {
            json!({"partyId": 0, "partyCharacters": [
                {"characterId": 9000, "partyMemberId": 1, "equipmentInsIds": [a, -1, -1]},
                {"characterId": 1, "partyMemberId": 2, "equipmentInsIds": [b, -1, -1]},
            ]})
        };
        assert!(party::save(&mut p, &info(5, 6)).is_ok());
        assert_eq!(p.parties[0].equips[1], [6, -1, -1]);
        assert!(party::save(&mut p, &info(5, 5)).is_err());
        assert!(party::save(&mut p, &info(5, 99_999)).is_err());
    }

    #[test]
    fn selling_pays_unequips_and_respects_the_lock() {
        let mut p = stocked();
        p.parties[0].equips[0] = vec![5, 6, -1];
        let price = MASTER.gear[&p.equips[&5].id].price;
        let before = p.zeny;
        let req = |i: i64| json!({"equipmentInsIds": [i]});
        assert!(sell(&mut p, &MASTER, &req(5)).is_ok());
        assert_eq!(p.zeny, before + price);
        assert_eq!(p.parties[0].equips[0], [-1, 6, -1]);
        lock(&mut p, &json!({"equipmentInsId": 6, "lockFlag": 1})).unwrap();
        assert!(sell(&mut p, &MASTER, &req(6)).is_err());
    }

    #[test]
    fn the_whole_box_encodes() {
        let v = json!({"userEquipments": list(&stocked())});
        assert!(
            crate::proto::pb_encode("APIProto.GetItemsMessage", &v)
                .unwrap()
                .len()
                > 50_000
        );
    }
}
