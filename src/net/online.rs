use crate::app::State;
use crate::clock::{DAY_MS, now_ms};
use crate::data::master::Master;
use crate::data::player::{NO_SUPPORT, Player};
use crate::hex;
use crate::net::handlers::{Ctx, Reply};
use crate::net::paging::{paged, split};
use crate::proto::{gzip, pb_encode};
use crate::rules::{REFUSED, supports};
use anyhow::Result;
use serde_json::{Value, json};
use time::OffsetDateTime;

pub const FIRST_RANK: i32 = 1;
const FIRST_LEAGUE: i32 = 1;
const FIRST_TITLE: i32 = 0;
const NO_GROUP: i64 = -1;
const NO_PENALTY: i64 = -1;
pub const NO_REPLAY: i64 = -1;
const LONGEST_NAME: usize = 20;

pub fn card(state: &State, master: &Master, p: &Player) -> Value {
    let last_access = match state.is_online(p) {
        true => now_ms(),
        false => p.last_seen.max(p.last_day * DAY_MS),
    };
    let mut support = supports::info(p, master, p.favorite_support.unwrap_or(NO_SUPPORT));
    if let Some(fields) = support.as_object_mut() {
        fields.remove("createTime");
    }
    json!({
        "userId": p.uid,
        "playerName": p.name,
        "playerRank": 1,
        "titleItemId": FIRST_TITLE,
        "characterId": p.favorite,
        "charaLevel": p.units.get(&p.favorite).map_or(1, |u| u.level),
        "shallotFormChangeId": -1,
        "costumeId": -1,
        "lastAccess": last_access,
        "favoriteSupport": support,
    })
}

pub fn people(state: &State, me: &Player, name: &str, req: &Value) -> Option<Reply> {
    let mut others = state.players.values().filter(|p| p.uid != me.uid);
    Some(match name {
        "GetProfileInfoRequest" => {
            let id = req["otherUserId"].as_i64().unwrap_or(-1);
            let p = others.find(|p| p.uid == id).unwrap_or(me);
            Reply::Ok(json!({
                "playerName": p.name,
                "friendCode": p.friend_code(),
                "ranking": FIRST_RANK,
                "seasonRank": FIRST_RANK,
                "titleItemId": FIRST_TITLE,
                "characterId": p.favorite,
                "costumeId": -1,
                "favoriteTagId": -1,
                "playStyleId": -1,
                "shallotFormChangeId": -1,
                "profileCharacterBgId": -1,
                "profileCardBgId": -1,
                "frameId": -1,
                "dispenserId": -1,
            }))
        }
        _ => return None,
    })
}

pub fn rename(p: &mut Player, req: &Value) -> Reply {
    let name = req["playerName"].as_str().unwrap_or_default().trim();
    let fits = (1..=LONGEST_NAME).contains(&name.chars().count());
    if !fits || name.chars().any(char::is_control) {
        return Reply::Fail(REFUSED);
    }
    p.name = name.into();
    Reply::Ok(json!({}))
}

pub fn top(c: &mut Ctx) -> Result<Reply> {
    let now = OffsetDateTime::now_utc();
    let nobody = json!({"sectionId": NO_GROUP});
    let v = json!({
        "seasonStartFlag": false,
        "currentMasterStatus": {"seasonEnableFlag": true, "seasonId": c.master.ranked.current(now)},
        "currentUserStatus": {"rank": FIRST_RANK, "leagueId": FIRST_LEAGUE, "currentGroup": nobody},
        "prevSeasonResult": {"prevSeasonId": -1, "prevRank": FIRST_RANK,
                             "prevLeagueId": FIRST_LEAGUE, "prevGroup": nobody},
        "record": {"bestRp": 0, "bestRank": FIRST_RANK},
        "tournamentStatus": {"tournamentInSessionFlag": false},
        "currentPenalty": {"unplayableTimeExpireAt": NO_PENALTY, "punishedCount": 0},
        "battleLimit": {"enable": false},
        "pvp3winStatus": {"seasonId": c.master.three_wins.current(now), "isSeasonOpen": false,
                          "unplayableTimeExpireAt": NO_PENALTY},
    });
    let blob = gzip(&pb_encode("APIProto.RatingTopInfoMessage", &v)?);
    Ok(split(c, "topInfoMessage", blob))
}

pub fn rewards(c: &Ctx, req: &Value) -> Result<Reply> {
    let season = c.master.ranked.current(OffsetDateTime::now_utc());
    let v = json!({"seasonId": season, "ratingLeagueId": FIRST_LEAGUE});
    let blob = gzip(&pb_encode("APIProto.GetRatingRewardMessage", &v)?);
    Ok(paged("items", &blob, req))
}

pub fn record() -> Reply {
    Reply::Ok(json!({"rank": FIRST_RANK, "bestRank": FIRST_RANK}))
}

pub fn session() -> Value {
    json!({"sessionKey": hex::encode(&rand::random::<[u8; 16]>())})
}

pub fn battle_id(req: &Value) -> String {
    format!("{:016x}", req["battleSeed"].as_i64().unwrap_or(0))
}

pub fn start(req: &Value) -> Reply {
    Reply::Ok(json!({"sessionInfo": session(), "sharedBattleId": battle_id(req)}))
}

pub fn result() -> Reply {
    Reply::Ok(json!({"completedMissionIdList": [], "userOnlineBattleId": NO_REPLAY}))
}
