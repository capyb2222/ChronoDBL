use crate::app::State;
use crate::config::{Bots, RANDOM, Team};
use crate::data::cat;
use crate::data::master::Master;
use crate::data::player::{MAX_SHARD, MAX_ZENKAI, Player};
use crate::net::handlers::Reply;
use crate::net::online::{FIRST_RANK, NO_REPLAY, battle_id, session};
use crate::rules::growth::MAX_LEVEL;
use crate::rules::supports;
use rand::seq::IndexedRandom;
use serde_json::{Value, json};

const TRAINING: i64 = 9;
const PARTY_SIZE: usize = 6;
const NO_FORM: i32 = -1;

fn copied(p: &Player, master: &Master) -> (Vec<Value>, Vec<Value>) {
    let id = p.battle_party.unwrap_or(p.main_party);
    let Some(party) = p.parties.iter().find(|t| t.id == id) else {
        return Default::default();
    };
    let slots = party.members.iter().zip(&party.equips).enumerate();
    let fighters = slots.filter_map(|(slot, (id, worn))| {
        let unit = p.units.get(id)?;
        let equips = worn.iter().filter_map(|e| p.equips.get(e));
        Some(json!({
            "characterId": id,
            "charaLevel": unit.level,
            "charaRank": master.stars(*id, p.count(cat::SHARD, *id)),
            "charaAwakenRank": master.awakening(p.count(cat::ZENKAI_SHARD, *id)),
            "partyMemberId": slot + 1,
            "equipmentIds": equips.map(|e| e.id).collect::<Vec<_>>(),
        }))
    });
    let owned = party.supports.iter().enumerate();
    let owned = owned.filter_map(|(slot, id)| Some((slot, *id, p.supports.get(id)?)));
    let helpers = owned.enumerate().map(|(n, (slot, id, support))| {
        json!({
            "supportId": id,
            "supportLevel": supports::level(p, master, id),
            "visualId": support.visual,
            "deckMemberId": slot + 1,
            "deckLeader": n == 0,
        })
    });
    (fighters.collect(), helpers.collect())
}

fn popular(team: &Team, master: &Master) -> Vec<Value> {
    let known = team.cards.iter().filter_map(|card| master.card(card));
    let fighters = known.take(PARTY_SIZE).enumerate().map(|(slot, c)| {
        let zenkai = if master.zenkai(c.id) { MAX_ZENKAI } else { 0 };
        json!({
            "characterId": c.id,
            "charaLevel": MAX_LEVEL,
            "charaRank": master.stars(c.id, MAX_SHARD),
            "charaAwakenRank": master.awakening(zenkai),
            "partyMemberId": slot + 1,
            "equipmentIds": [],
        })
    });
    fighters.collect()
}

fn opponent(choice: &str, bots: &Bots, p: &Player, master: &Master, req: &Value) -> Value {
    let team = match choice {
        RANDOM => bots.teams.choose(&mut rand::rng()),
        name => bots.team(name),
    };
    let fighters = team.map(|t| (t.name.as_str(), popular(t, master)));
    let (name, (fighters, helpers)) = match fighters {
        Some((name, fighters)) if !fighters.is_empty() => (name, (fighters, Vec::new())),
        _ => (p.name.as_str(), copied(p, master)),
    };
    json!({
        "userId": req["userId"],
        "playerName": name,
        "playerRank": FIRST_RANK,
        "battleCharacterList": fighters,
        "shallotFormChangeId": NO_FORM,
        "battleSupportList": helpers,
    })
}

fn is_bot(req: &Value) -> bool {
    req["battleType"] == TRAINING && req["userId"].as_i64().is_some_and(|id| id < 0)
}

pub fn handle(
    st: &State,
    bots: &Bots,
    master: &Master,
    p: &mut Player,
    name: &str,
    req: &Value,
) -> Option<Reply> {
    Some(Reply::Ok(match name {
        "GetRatingBattleInfoRequest" => {
            p.battle_party = req["partyId"].as_i64().map(|id| id as i32);
            json!({"sessionInfo": session()})
        }
        "GetPlayerBattleStatusRequest" if is_bot(req) => {
            opponent(&st.opponent, bots, p, master, req)
        }
        "PlayRatingBattleRequest" => {
            json!({"sharedBattleId": battle_id(req), "randomSeed": rand::random_range(1..i32::MAX)})
        }
        "GetResultRatingBattleRequest" => json!({
            "afterRank": FIRST_RANK,
            "completedMissionIdList": [],
            "userOnlineBattleId": NO_REPLAY,
        }),
        _ => return None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, MINE};
    use crate::data::master::SAMPLE as MASTER;
    use crate::data::player::Equip;
    use crate::proto::{encode_response, message};
    use crate::rules::growth;

    const GOKU: i32 = 756;
    const BABIDI: i32 = 8016;

    fn fight(choice: &str, p: &Player) -> Value {
        let req = json!({"userId": -20181061, "seasonId": 306, "battleType": TRAINING});
        let answer = opponent(choice, &Config::sample().bots, p, &MASTER, &req);
        let m = message("Scream.Api.GetPlayerBattleStatusResponse").unwrap();
        encode_response(m, 0, 0, &answer).unwrap();
        answer
    }

    #[test]
    fn the_copy_has_the_same_party_equipment_and_supporters() {
        let mut p = Player::sample();
        growth::max_unit(&mut p, &MASTER, GOKU, true);
        supports::max(&mut p, &MASTER, BABIDI);
        let gear = Equip {
            id: 100,
            locked: false,
            slots: [[-1; 6]; 3],
        };
        p.equips.insert(7, gear);
        p.parties[1].members = vec![GOKU, -1, 9000, -1, -1, -1];
        p.parties[1].equips[0] = vec![-1, 7, -1];
        p.parties[1].supports[2] = BABIDI;
        p.battle_party = Some(1);
        let answer = fight(MINE, &p);
        let fighters = answer["battleCharacterList"].as_array().unwrap();
        assert_eq!(fighters.len(), 2);
        assert_eq!(fighters[0]["characterId"], GOKU);
        assert_eq!(fighters[0]["charaLevel"], MAX_LEVEL);
        assert_eq!(fighters[0]["charaRank"], 14);
        assert_eq!(fighters[0]["equipmentIds"], json!([100]));
        assert_eq!(fighters[1]["characterId"], 9000);
        assert_eq!(fighters[1]["partyMemberId"], 3);
        assert_eq!(fighters[1]["charaRank"], 0);
        let helpers = answer["battleSupportList"].as_array().unwrap();
        assert_eq!(helpers.len(), 1);
        assert_eq!(helpers[0]["supportLevel"], 99);
        assert_eq!(helpers[0]["deckMemberId"], 3);
        assert_eq!(helpers[0]["deckLeader"], true);
        assert_eq!(answer["playerName"], p.name);
    }

    #[test]
    fn every_popular_team_has_six_different_characters() {
        let p = Player::sample();
        let teams = Config::sample().bots.teams;
        assert!(!teams.is_empty());
        for team in &teams {
            let answer = fight(&team.name, &p);
            let fighters = answer["battleCharacterList"].as_array().unwrap();
            let mut ids: Vec<_> = fighters.iter().map(|f| f["characterId"].as_i64()).collect();
            ids.sort();
            ids.dedup();
            assert_eq!(ids.len(), PARTY_SIZE, "{}", team.name);
            assert_eq!(answer["playerName"], team.name);
            assert!(fighters.iter().all(|f| f["charaRank"] == 14));
        }
        let drawn = fight(RANDOM, &p);
        assert!(teams.iter().any(|t| drawn["playerName"] == t.name));
    }

    #[test]
    fn a_team_without_known_cards_becomes_a_copy() {
        let p = Player::sample();
        let bots = Bots {
            opponent: "typo".into(),
            teams: vec![Team {
                name: "typo".into(),
                cards: vec!["DBL00-00X".into()],
            }],
        };
        let answer = opponent("typo", &bots, &p, &MASTER, &json!({"userId": -1}));
        assert_eq!(answer["playerName"], p.name);
        assert_eq!(answer["battleCharacterList"][0]["characterId"], 9000);
    }
}
