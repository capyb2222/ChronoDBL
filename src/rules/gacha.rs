use crate::clock::{DAY_MS, now_ms};
use crate::data::cat;
use crate::data::master::{Entry, Master, Pack, Series};
use crate::data::player::{Player, item_ins};
use crate::rules::{NOT_ENOUGH, REFUSED, supports};
use rand::Rng;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use time::OffsetDateTime;

const LAST_NORMAL_KIND: i16 = 2;
const HISTORY: usize = 50;
const PITY_DROPS: i32 = 450;

pub struct Pull {
    pub rewards: Vec<Value>,
    pub bonus: Vec<Value>,
    pub consumed: Value,
}

pub fn pick<'a>(entries: &'a [Entry], rng: &mut impl Rng) -> Option<&'a Entry> {
    let total: u64 = entries.iter().map(|e| e.weight as u64).sum();
    if total == 0 {
        return None;
    }
    let mut roll = rng.random_range(0..total);
    for e in entries {
        if roll < e.weight as u64 {
            return Some(e);
        }
        roll -= e.weight as u64;
    }
    None
}

pub fn step(player: &Player, master: &Master, series: i32) -> i16 {
    if master.last_step(series) < 1 {
        return -1;
    }
    player.steps.get(&series).copied().unwrap_or(1)
}

fn next_step(master: &Master, pack: &Pack) -> i16 {
    let last = master.last_step(pack.series);
    if pack.step < last {
        return pack.step + 1;
    }
    let series = &master.series[&pack.series];
    if series.step_up != 0 && series.return_to > 0 {
        series.return_to
    } else {
        last
    }
}

pub fn start_dash_window(player: &Player, series: &Series) -> Option<(i64, i64)> {
    let begin = player.created();
    let days = series.start_dash_days.max(0);
    (series.start_dash != 0).then_some((begin, begin + days * DAY_MS))
}

fn open(player: &Player, series: &Series, now: OffsetDateTime) -> bool {
    let ms = (now.unix_timestamp_nanos() / 1_000_000) as i64;
    series.active(now) && start_dash_window(player, series).is_none_or(|(_, end)| ms < end)
}

pub fn infos(player: &Player, master: &Master, only: Option<&[i32]>, now: OffsetDateTime) -> Value {
    let mut out = Vec::new();
    for s in master.series.values() {
        if only.is_some_and(|o| !o.contains(&s.id))
            || s.kind > LAST_NORMAL_KIND
            || !open(player, s, now)
        {
            continue;
        }
        let current = step(player, master, s.id);
        for p in master.packs_of(s.id).filter(|p| p.active(now)) {
            if !master.tables.contains_key(&p.id) || (p.step > 0 && p.step != current) {
                continue;
            }
            let drawn = player.draws.get(&p.id).copied().unwrap_or(0);
            if p.draw_limit > 0 && drawn >= p.draw_limit as i32 {
                continue;
            }
            out.push(json!({
                "gashaPackId": p.id,
                "gashaSeriesId": s.id,
                "currentDrawCount": drawn,
                "startDashFlag": s.start_dash != 0,
                "stepNumber": p.step,
                "unlockStatus": 1,
                "statusMaxFlag": s.status_max != 0,
                "guaranteeItem": guarantee(player, master, s.id),
            }));
        }
    }
    Value::Array(out)
}

pub fn open_banners(master: &Master, now: OffsetDateTime) -> usize {
    let sells = |s: &Series| {
        master
            .packs_of(s.id)
            .any(|p| p.active(now) && master.tables.contains_key(&p.id))
    };
    master
        .series
        .values()
        .filter(|s| s.kind <= LAST_NORMAL_KIND && s.active(now) && sells(s))
        .count()
}

fn guarantee(player: &Player, master: &Master, series: i32) -> Value {
    let Some(e) = master.pity.get(&series) else {
        return json!({"remainCount": 0, "itemType": -1, "itemId": -1, "itemNum": 0, "guaranteeType": 0});
    };
    let left = PITY_DROPS - player.pity.get(&series).copied().unwrap_or(0);
    json!({"remainCount": left, "itemType": e.kind, "itemId": e.id, "itemNum": e.num, "guaranteeType": 0})
}

fn count_pity(
    player: &mut Player,
    master: &Master,
    series: &Series,
    rewards: &[Value],
) -> Option<Value> {
    let e = master.pity.get(&series.id)?;
    let n = player.pity.entry(series.id).or_insert(0);
    let (mut hit, mut due) = (false, false);
    for r in rewards {
        *n += 1;
        hit |= r["item"]["categoryId"] == e.kind && r["item"]["itemId"] == e.id;
        due |= !hit && *n == PITY_DROPS;
    }
    if hit || due {
        *n = 0;
    }
    due.then(|| give(player, master, series, e.kind, e.id, e.num))
}

pub fn active_tickets(master: &Master, now: OffsetDateTime) -> BTreeSet<i32> {
    master
        .packs
        .values()
        .filter(|p| p.cost_type == cat::GASHA_TICKET && p.active(now))
        .filter(|p| {
            master
                .series
                .get(&p.series)
                .is_some_and(|s| s.kind <= LAST_NORMAL_KIND && s.active(now))
        })
        .map(|p| p.cost_id)
        .collect()
}

#[cfg(test)]
fn draws(master: &Master, pack: i32) -> i32 {
    master
        .tables
        .get(&pack)
        .map_or(0, |t| t.iter().map(|t| t.draws as i32).sum())
}

pub fn execute(
    player: &mut Player,
    master: &Master,
    pack_id: i32,
    now: OffsetDateTime,
    rng: &mut impl Rng,
) -> Result<Pull, i16> {
    let pack = master.packs.get(&pack_id).ok_or(REFUSED)?;
    let tables = master.tables.get(&pack_id).ok_or(REFUSED)?;
    let series = master.series.get(&pack.series).ok_or(REFUSED)?;
    let drawn = player.draws.get(&pack_id).copied().unwrap_or(0);
    let limit = pack.draw_limit > 0 && drawn >= pack.draw_limit as i32;
    let wrong_step = pack.step > 0 && pack.step != step(player, master, pack.series);
    if limit || wrong_step || !open(player, series, now) || !pack.active(now) {
        return Err(REFUSED);
    }
    let left = player
        .consume(pack.cost_type, pack.cost_id, pack.cost as i64)
        .ok_or(NOT_ENOUGH)?;

    let mut rewards = Vec::new();
    for t in tables {
        for _ in 0..t.draws {
            if let Some(e) = pick(&t.entries, rng) {
                rewards.push(give(player, master, series, e.kind, e.id, e.num));
            }
        }
    }
    let mut bonus: Vec<Value> = master
        .bonuses
        .get(&pack.reward_pack)
        .into_iter()
        .flatten()
        .map(|b| give(player, master, series, b.kind, b.id, b.num))
        .collect();

    bonus.extend(count_pity(player, master, series, &rewards));

    record(player, pack, &rewards);
    *player.draws.entry(pack_id).or_insert(0) += 1;
    if pack.step > 0 {
        player.steps.insert(pack.series, next_step(master, pack));
    }
    Ok(Pull {
        rewards,
        bonus,
        consumed: item_ins(pack.cost_type, pack.cost_id, left, -(pack.cost as i64)),
    })
}

fn give(
    player: &mut Player,
    master: &Master,
    series: &Series,
    kind: i16,
    id: i32,
    n: i32,
) -> Value {
    if kind == cat::SUPPORT_SHARD
        && let Some(reward) = supports::grant(player, master, id, n as i64)
    {
        return reward;
    }
    let rate = master.medal_rates.get(&(kind, id)).copied().unwrap_or(0);
    player.grant_capped(kind, id, n as i64, series.medal, rate)
}

fn record(player: &mut Player, pack: &Pack, rewards: &[Value]) {
    let items: Vec<Value> = rewards
        .iter()
        .map(|r| json!({"gashaItem1": r["item"], "gashaItem2": {"categoryId": -1, "itemId": -1, "itemCount": 0, "itemCountReal": 0}}))
        .collect();
    player.history.insert(
        0,
        json!({
            "gashaDatetime": now_ms(),
            "gashaId": pack.id,
            "consumeItem": {"categoryId": pack.cost_type, "itemId": pack.cost_id, "itemCount": pack.cost},
            "gashaItemList": items,
        }),
    );
    player.history.truncate(HISTORY);
}

pub fn new_day(player: &mut Player, master: &Master) {
    for s in master.series.values().filter(|s| s.reset_mode == 1) {
        player.steps.remove(&s.id);
        for p in master.packs_of(s.id) {
            player.draws.remove(&p.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::master::SAMPLE as MASTER;
    use rand::SeedableRng;
    use rand::rngs::StdRng;
    use time::macros::datetime;

    const NOW: OffsetDateTime = datetime!(2026-12-25 12:00 UTC);

    #[test]
    fn step_up_banner_costs_loops_and_guarantees_a_sparking() {
        let mut p = Player::sample();
        p.free_stone = 3000;
        let mut rng = StdRng::seed_from_u64(1);
        for (pack, left) in [(2045401, 2000), (2045402, 1000), (2045403, 0), (2045404, 0)] {
            assert_eq!(step(&p, &MASTER, 2045400), (pack % 10) as i16);
            let pull = execute(&mut p, &MASTER, pack, NOW, &mut rng).ok().unwrap();
            assert_eq!(pull.rewards.len(), 10);
            assert_eq!(p.count(cat::STONE, 0), left);
            let last = pull.rewards[9]["item"]["itemId"].as_i64().unwrap() as i32;
            assert!(MASTER.characters[&last].rarity >= 2);
        }
        assert_eq!(step(&p, &MASTER, 2045400), 1);
        assert_eq!(
            execute(&mut p, &MASTER, 2045401, NOW, &mut rng).err(),
            Some(NOT_ENOUGH)
        );
        assert_eq!(
            execute(&mut p, &MASTER, 2045403, NOW, &mut rng).err(),
            Some(REFUSED)
        );
    }

    #[test]
    fn observed_rates_match_the_master_weights() {
        let t = &MASTER.tables[&2045401][0];
        let mut rng = StdRng::seed_from_u64(7);
        let n = 400_000;
        let mut by_rarity = [0u32; 5];
        for _ in 0..n {
            let e = pick(&t.entries, &mut rng).unwrap();
            by_rarity[MASTER.characters[&e.id].rarity as usize] += 1;
        }
        let rate = |i: usize| by_rarity[i] as f64 / n as f64 * 100.0;
        assert!((rate(0) - 54.65).abs() < 0.4);
        assert!((rate(1) - 35.0).abs() < 0.4);
        assert!((rate(2) - 10.0).abs() < 0.3);
        assert!((rate(3) - 0.35).abs() < 0.05);
    }

    #[test]
    fn start_dash_banners_expire_after_their_window() {
        let mut p = Player::sample();
        let now_ms = (NOW.unix_timestamp_nanos() / 1_000_000) as i64;
        let has = |p: &Player| {
            infos(p, &MASTER, Some(&[1600900]), NOW)
                .as_array()
                .unwrap()
                .iter()
                .any(|i| i["gashaPackId"] == 1600901)
        };
        for u in p.units.values_mut() {
            u.created = now_ms - 13 * DAY_MS;
        }
        assert!(has(&p));
        for u in p.units.values_mut() {
            u.created = now_ms - 14 * DAY_MS;
        }
        assert!(!has(&p));
    }

    #[test]
    fn pity_resets_on_every_payout_and_every_natural_drop() {
        let target = MASTER.pity[&2045400].id;
        assert_eq!(MASTER.characters[&target].asset, "0756_Gkf_756");
        let mut payouts = 0;
        for seed in 0..40 {
            let mut p = Player::sample();
            p.free_stone = 1_000_000;
            let mut rng = StdRng::seed_from_u64(seed);
            let mut since = 0;
            for _ in 1..=150 {
                let id = 2045400 + step(&p, &MASTER, 2045400) as i32;
                let out = execute(&mut p, &MASTER, id, NOW, &mut rng).ok().unwrap();
                let hit = |v: &Value| v["item"]["categoryId"] == 3 && v["item"]["itemId"] == target;
                let natural = out.rewards.iter().any(hit);
                let paid = out.bonus.iter().filter(|v| hit(v)).count();
                since += 10;
                assert_eq!(paid, (since == 450 && !natural) as usize);
                payouts += paid;
                if natural || paid > 0 {
                    since = 0;
                }
                let left = guarantee(&p, &MASTER, 2045400)["remainCount"]
                    .as_i64()
                    .unwrap();
                assert_eq!(left, 450 - since);
            }
        }
        assert!(payouts > 15);
    }

    #[test]
    fn every_listed_banner_carries_a_guarantee_object() {
        let p = Player::sample();
        for i in infos(&p, &MASTER, None, NOW).as_array().unwrap() {
            assert!(i["guaranteeItem"].is_object());
        }
    }

    #[test]
    fn every_active_banner_can_be_pulled() {
        let mut rng = StdRng::seed_from_u64(3);
        let base = Player::sample();
        let list = infos(&base, &MASTER, None, NOW);
        assert!(list.as_array().unwrap().len() > 100);
        for i in list.as_array().unwrap() {
            let id = i["gashaPackId"].as_i64().unwrap() as i32;
            let mut p = base.clone();
            let k = &MASTER.packs[&id];
            p.add_item(k.cost_type, k.cost_id, k.cost as i64);
            let pull = execute(&mut p, &MASTER, id, NOW, &mut rng).ok().unwrap();
            assert_eq!(pull.rewards.len() as i32, draws(&MASTER, id), "pack {id}");
        }
    }
}
