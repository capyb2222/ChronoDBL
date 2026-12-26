use crate::clock::{HOUR_MS, now_ms};
use crate::data::player::Player;
use crate::proto::{gzip, pb_encode};
use anyhow::Result;
use serde_json::{Value, json};

const SELECTED: i32 = 2;
const MISSION_PLAN: i32 = 1000;
const STAMP_SHEET: i32 = 100;

struct Plan {
    id: i32,
    group: i32,
    hours: i64,
}

const PLANS: [Plan; 2] = [
    Plan {
        id: STAMP_SHEET,
        group: 100,
        hours: 360,
    },
    Plan {
        id: MISSION_PLAN,
        group: 1,
        hours: 336,
    },
];

fn window(p: &mut Player, plan: &Plan, now: i64) -> (i64, i64) {
    let length = plan.hours * HOUR_MS;
    let begin = p.plans.entry(plan.id).or_insert(now);
    if now >= *begin + length {
        *begin = now;
    }
    (*begin, *begin + length)
}

pub fn select(p: &mut Player, id: i32) -> Option<i64> {
    let plan = PLANS.iter().find(|x| x.id == id)?;
    Some(window(p, plan, now_ms()).1)
}

pub fn statuses(p: &mut Player) -> Value {
    let now = now_ms();
    PLANS
        .iter()
        .map(|plan| {
            let (begin, end) = window(p, plan, now);
            json!({
                "missionPlanId": plan.id,
                "missionPlanGroupId": plan.group,
                "missionPlanPoint": 0,
                "missionPlanStatus": SELECTED,
                "missionPlanBeginDate": begin,
                "missionPlanEndDate": end,
                "missionPlanRewardFlg": 0,
            })
        })
        .collect()
}

pub fn detail(p: &mut Player) -> Result<Vec<u8>> {
    let (begin, end) = window(p, &PLANS[1], now_ms());
    let v = json!({
        "missionPlanId": MISSION_PLAN,
        "missionPlanSeasonId": 1,
        "missionPlanPoint": 0,
        "missionPlanStatus": SELECTED,
        "missionPlanBeginDate": begin,
        "missionPlanEndDate": end,
        "missionPlanStatusDetail": [{"missionPlanId": MISSION_PLAN, "missionplanUnlockType": 0}],
    });
    Ok(gzip(&pb_encode(
        "APIProto.GetMissionPlanStatusMessage",
        &v,
    )?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans_keep_their_window_and_renew_after_it_ends() {
        let mut p = Player::sample();
        let first = window(&mut p, &PLANS[0], 1_000);
        assert_eq!(first, (1_000, 1_000 + 360 * HOUR_MS));
        assert_eq!(window(&mut p, &PLANS[0], first.1 - 1), first);
        assert_eq!(window(&mut p, &PLANS[0], first.1).0, first.1);
        assert_eq!(select(&mut p, 7), None);
    }
}
