use crate::data::cat;
use crate::data::player::Player;
use crate::rules::REFUSED;
use serde_json::{Value, json};
use std::collections::BTreeSet;

const PARTY_SIZE: usize = 6;
const SLOTS: usize = 3;

fn int(v: &Value) -> i64 {
    v.as_i64().unwrap_or(-1)
}

pub fn save(p: &mut Player, info: &Value) -> Result<Value, i16> {
    let id = int(&info["partyId"]) as i32;
    let mut members = vec![-1; PARTY_SIZE];
    let mut equips = vec![vec![-1; SLOTS]; PARTY_SIZE];
    for c in info["partyCharacters"].as_array().into_iter().flatten() {
        let slot = (int(&c["partyMemberId"]) as usize).wrapping_sub(1);
        let who = int(&c["characterId"]) as i32;
        if slot >= PARTY_SIZE || (who >= 0 && !p.units.contains_key(&who)) {
            return Err(REFUSED);
        }
        members[slot] = who.max(-1);
        let worn = c["equipmentInsIds"].as_array().into_iter().flatten();
        for (e, v) in equips[slot].iter_mut().zip(worn) {
            *e = int(v).max(-1);
        }
    }
    let used = members.iter().filter(|m| **m >= 0).count();
    let unique: BTreeSet<_> = members.iter().filter(|m| **m >= 0).collect();
    let worn: Vec<i64> = equips
        .iter()
        .flatten()
        .copied()
        .filter(|e| *e >= 0)
        .collect();
    let once: BTreeSet<_> = worn.iter().collect();
    if once.len() != worn.len() || !worn.iter().all(|e| p.equips.contains_key(e)) {
        return Err(REFUSED);
    }
    if used == 0 || unique.len() != used {
        return Err(REFUSED);
    }
    let party = p.parties.iter_mut().find(|t| t.id == id).ok_or(REFUSED)?;
    if let Some(n) = info["partyName"].as_str() {
        party.name = n.into();
    }
    party.members = members;
    party.equips = equips;
    party.theme = info["themeTagElementId"].as_i64().unwrap_or(-1) as i32;
    p.bump(cat::PARTY);
    Ok(json!({}))
}

pub fn select(p: &mut Player, id: i64) -> Result<Value, i16> {
    let id = id as i32;
    if !p.parties.iter().any(|t| t.id == id) {
        return Err(REFUSED);
    }
    p.main_party = id;
    p.bump(cat::PARTY);
    Ok(json!({}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_party_only_takes_owned_and_unique_units() {
        let mut p = Player::sample();
        p.add_unit(0);
        let info = |ids: &[i32]| {
            let c: Vec<Value> = ids
                .iter()
                .enumerate()
                .map(|(i, id)| json!({"characterId": id, "partyMemberId": i + 1, "equipmentInsIds": [-1, -1, -1]}))
                .collect();
            json!({"partyId": 2, "partyName": "A", "partyCharacters": c, "themeTagElementId": 7})
        };
        assert!(save(&mut p, &info(&[0, 9000])).is_ok());
        assert_eq!(p.parties[2].members, [0, 9000, -1, -1, -1, -1]);
        assert_eq!(p.parties[2].theme, 7);
        for id in [1, 2, 3, 6] {
            p.add_unit(id);
        }
        assert!(save(&mut p, &info(&[0, 9000, 1, 2, 3, 6])).is_ok());
        assert_eq!(p.parties[2].members, [0, 9000, 1, 2, 3, 6]);
        assert!(save(&mut p, &info(&[0, 0])).is_err());
        assert!(save(&mut p, &info(&[4])).is_err());
        assert!(select(&mut p, 2).is_ok());
        assert!(select(&mut p, 99).is_err());
    }
}
