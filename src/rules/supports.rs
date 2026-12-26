use crate::clock::now_ms;
use crate::data::cat;
use crate::data::master::{Master, SupportItem};
use crate::data::player::{CONVERTED, NO_SUPPORT, Player, SUPPORT_SLOTS, Support, item_ins};
use crate::rules::REFUSED;
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub fn copies(p: &Player, master: &Master, id: i32) -> i64 {
    master
        .support_item(id)
        .map_or(0, |item| p.count(cat::SUPPORT_SHARD, item.id))
}

pub fn level(p: &Player, master: &Master, id: i32) -> i32 {
    master
        .support_level(copies(p, master, id))
        .map_or(0, |l| l.level)
}

pub fn info(p: &Player, master: &Master, id: i32) -> Value {
    let owned = p.supports.get(&id);
    json!({
        "supportId": owned.map_or(NO_SUPPORT, |_| id),
        "supportLevel": owned.map_or(0, |_| level(p, master, id)),
        "visualId": owned.map_or(0, |s| s.visual),
        "createTime": owned.map_or(0, |s| s.created),
    })
}

pub fn list(p: &Player, master: &Master) -> Value {
    p.supports.keys().map(|id| info(p, master, *id)).collect()
}

fn own(p: &mut Player, item: &SupportItem) -> Option<Value> {
    if p.supports.contains_key(&item.support) {
        return None;
    }
    p.supports.insert(
        item.support,
        Support {
            visual: item.visual,
            created: now_ms(),
        },
    );
    p.bump(cat::CREATE_SUPPORT);
    Some(item_ins(cat::CREATE_SUPPORT, item.support, 1, 1))
}

pub fn grant(p: &mut Player, master: &Master, id: i32, n: i64) -> Option<Value> {
    let item = master.support_items.get(&id)?;
    let base = master.support_item(item.support)?;
    let mut ins: Vec<Value> = own(p, base).into_iter().collect();
    if item.id != base.id && p.count(cat::SUPPORT_SHARD, item.id) < item.limit {
        let total = p.add_item(cat::SUPPORT_SHARD, item.id, 1);
        ins.push(item_ins(cat::SUPPORT_SHARD, item.id, total, 1));
    }
    let room = master.support_copies() - p.count(cat::SUPPORT_SHARD, base.id);
    let fit = n.min(room.max(0));
    let total = p.add_item(cat::SUPPORT_SHARD, base.id, fit);
    let mut copies = item_ins(cat::SUPPORT_SHARD, base.id, total, n);
    copies["realVar"] = fit.into();
    ins.push(copies);
    let (medal, rate) = master.support_excess;
    let extra = (n - fit) * rate;
    if extra > 0 {
        let total = p.add_item(cat::MEDAL, medal, extra);
        ins.push(item_ins(cat::MEDAL, medal, total, extra));
    }
    Some(json!({
        "resultCode": if fit < n { CONVERTED } else { 0 },
        "item": {"categoryId": cat::SUPPORT_SHARD, "itemId": id, "itemCount": n},
        "itemInsList": ins,
    }))
}

pub fn max(p: &mut Player, master: &Master, id: i32) {
    let items = master.support_items.values().filter(|i| i.support == id);
    for item in items {
        own(p, item);
        let most = if item.limit > 0 {
            item.limit
        } else {
            master.support_copies()
        };
        let missing = most - p.count(cat::SUPPORT_SHARD, item.id);
        if missing > 0 {
            p.add_item(cat::SUPPORT_SHARD, item.id, missing);
        }
    }
}

pub fn set_visual(p: &mut Player, master: &Master, req: &Value) -> Result<Value, i16> {
    let id = number(&req["supportId"]);
    let visual = number(&req["visualId"]);
    let unlocked = master
        .support_level(copies(p, master, id))
        .map_or(0, |l| l.visuals);
    let open = master
        .support_items
        .values()
        .filter(|i| i.support == id && p.count(cat::SUPPORT_SHARD, i.id) > 0)
        .any(|i| (i.visual..=i.visual + unlocked).contains(&visual));
    let support = p.supports.get_mut(&id).filter(|_| open).ok_or(REFUSED)?;
    support.visual = visual;
    p.bump(cat::CREATE_SUPPORT);
    Ok(json!({}))
}

pub fn set_favorite(p: &mut Player, req: &Value) -> Result<Value, i16> {
    let id = number(&req["supportId"]);
    if id >= 0 && !p.supports.contains_key(&id) {
        return Err(REFUSED);
    }
    p.favorite_support = (id >= 0).then_some(id);
    p.bump(cat::FAVORITE_SUPPORT);
    Ok(json!({}))
}

pub fn save_deck(p: &mut Player, info: &Value) -> Result<Value, i16> {
    let deck = number(&info["deckId"]);
    let mut slots = [NO_SUPPORT; SUPPORT_SLOTS];
    for c in info["deckCharacters"].as_array().into_iter().flatten() {
        let id = number(&c["supportId"]);
        let slot = (number(&c["deckMemberId"]) as usize).wrapping_sub(1);
        if slot >= SUPPORT_SLOTS || (id >= 0 && !p.supports.contains_key(&id)) {
            return Err(REFUSED);
        }
        slots[slot] = id.max(NO_SUPPORT);
    }
    let used = || slots.iter().filter(|id| **id >= 0);
    if used().collect::<BTreeSet<_>>().len() != used().count() {
        return Err(REFUSED);
    }
    let party = p.parties.iter_mut().find(|t| t.id == deck);
    party.ok_or(REFUSED)?.supports = slots.to_vec();
    p.bump(cat::PARTY);
    Ok(json!({}))
}

fn number(v: &Value) -> i32 {
    v.as_i64().unwrap_or(-1) as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::master::SAMPLE as MASTER;

    const BABIDI: i32 = 8016;
    const BABIDI_ART: i32 = 9016;

    fn give(p: &mut Player, id: i32, n: i64) -> Value {
        grant(p, &MASTER, id, n).unwrap()
    }

    #[test]
    fn copies_raise_the_level_and_extras_become_medals() {
        let mut p = Player::sample();
        let first = give(&mut p, BABIDI, 1);
        let ins = first["itemInsList"].as_array().unwrap();
        assert_eq!(ins[0]["itemType"], cat::CREATE_SUPPORT);
        assert_eq!((ins.len(), level(&p, &MASTER, BABIDI)), (2, 1));
        for (more, reached) in [(28, 29), (2, 29), (1, 30), (72, 98), (6, 98)] {
            give(&mut p, BABIDI, more);
            assert_eq!(level(&p, &MASTER, BABIDI), reached);
        }
        let last = give(&mut p, BABIDI, 3);
        assert_eq!(level(&p, &MASTER, BABIDI), 99);
        assert_eq!(last["resultCode"], CONVERTED);
        assert_eq!(last["itemInsList"][0]["realVar"], 1);
        assert_eq!(p.count(cat::MEDAL, 20), 1200);
        assert!(grant(&mut p, &MASTER, 1, 1).is_none());
    }

    #[test]
    fn the_other_art_comes_with_a_copy_and_is_kept_once() {
        let mut p = Player::sample();
        give(&mut p, BABIDI_ART, 1);
        give(&mut p, BABIDI_ART, 1);
        assert_eq!(p.count(cat::SUPPORT_SHARD, BABIDI_ART), 1);
        assert_eq!(copies(&p, &MASTER, BABIDI), 2);
        let mut pick = |visual| {
            let req = json!({"supportId": BABIDI, "visualId": visual});
            set_visual(&mut p, &MASTER, &req).is_ok()
        };
        assert!(pick(11) && pick(1));
        assert!(!pick(12) && !pick(2) && !pick(0));
        max(&mut p, &MASTER, BABIDI);
        assert_eq!(level(&p, &MASTER, BABIDI), 99);
        let req = json!({"supportId": BABIDI, "visualId": 14});
        assert!(set_visual(&mut p, &MASTER, &req).is_ok());
        assert_eq!(info(&p, &MASTER, BABIDI)["visualId"], 14);
    }

    #[test]
    fn a_deck_only_takes_owned_and_unique_supporters() {
        let mut p = Player::sample();
        for id in [8000, 8001] {
            max(&mut p, &MASTER, id);
        }
        let mut deck = |ids: &[i32]| {
            let slots: Vec<Value> = ids
                .iter()
                .enumerate()
                .map(|(i, id)| json!({"supportId": id, "deckMemberId": i + 1}))
                .collect();
            save_deck(&mut p, &json!({"deckId": 1, "deckCharacters": slots})).is_ok()
        };
        assert!(deck(&[-1, -1, -1, -1, -1, -1]));
        assert!(!deck(&[8000, 8000]));
        assert!(!deck(&[8002]));
        assert!(!deck(&[-1, -1, -1, -1, -1, -1, 8000]));
        assert!(deck(&[8001, -1, 8000]));
        assert_eq!(p.parties[1].supports, [8001, -1, 8000, -1, -1, -1]);
        assert!(set_favorite(&mut p, &json!({"supportId": 8002})).is_err());
        assert!(set_favorite(&mut p, &json!({"supportId": 8001})).is_ok());
        assert_eq!(p.favorite_support, Some(8001));
    }
}
