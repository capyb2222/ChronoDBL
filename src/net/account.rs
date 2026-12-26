use crate::clock::{DAY_MS, now_ms};
use crate::data::cat;
use crate::data::master::Master;
use crate::data::player::{NO_SUPPORT, Player};
use crate::net::handlers::{Ctx, Reply};
use crate::net::paging::paged;
use crate::proto::{gzip, pb_encode};
use crate::rules::{equips, gacha, plans, supports};
use anyhow::Result;
use serde_json::{Map, Value, json};

const CACHED: &str = "items";
const COUNTED: [(i16, &str); 18] = [
    (cat::SHARD, "userShards"),
    (cat::SOUL, "userSouls"),
    (cat::TRAINING, "userTrainingItems"),
    (cat::GASHA_TICKET, "userGashaTickets"),
    (cat::DRAGONBALL, "userDragonballs"),
    (cat::GENERAL, "userGeneralItems"),
    (cat::ENERGY_TICKET, "userItemStaminaRecovers"),
    (cat::BLUEPRINT, "userEquipmentBlueprints"),
    (cat::PIECE, "userPieces"),
    (cat::MULTI_SHARD, "userMultiShards"),
    (cat::ZENKAI_SHARD, "userAwakenShards"),
    (cat::BOOST_BASE, "userArtsBoostBases"),
    (cat::BOOST_SPHERE, "userArtsBoostSpheres"),
    (cat::ITEM_PACK, "userItemPacks"),
    (cat::BOOK, "userItemBooks"),
    (cat::SUPPORT_SHARD, "userSupportShards"),
    (cat::BOOK_ILLUSTRATION, "userItemIllustrations"),
    (cat::DISPENSER, "userItemDispensers"),
];

fn counts(p: &Player, kind: i16) -> Value {
    p.items
        .get(&kind)
        .into_iter()
        .flatten()
        .map(|(id, n)| json!({"itemId": id, "itemNum": n}))
        .collect()
}

fn units(p: &Player) -> Value {
    p.units
        .iter()
        .map(|(id, u)| {
            json!({
                "characterId": id,
                "charaExp": u.exp,
                "charaLevel": u.level,
                "dispatchFlag": false,
                "artsBoostList": u.arts,
                "friendshipPoint": 0,
                "friendshipLevel": 0,
                "friendshipLapNum": 1,
                "createTime": u.created,
            })
        })
        .collect()
}

fn party(p: &Player) -> Value {
    let infos: Vec<Value> = p
        .parties
        .iter()
        .map(|t| {
            let members: Vec<Value> = t
                .members
                .iter()
                .zip(&t.equips)
                .enumerate()
                .map(|(i, (id, eq))| {
                    json!({"characterId": id, "partyMemberId": i + 1, "equipmentInsIds": eq})
                })
                .collect();
            let supports: Vec<Value> = t
                .supports
                .iter()
                .enumerate()
                .map(|(i, id)| json!({"supportId": id, "deckMemberId": i + 1}))
                .collect();
            json!({"partyId": t.id, "partyName": t.name, "partyCharacters": members,
                   "themeTagElementId": t.theme, "deckSupports": supports})
        })
        .collect();
    json!({"mainPartyId": p.main_party, "partyInfos": infos})
}

fn avatar() -> Value {
    json!({
        "avatarStatus": {"costumeId": 0, "accessory2Id": 0, "synchroCharacterId": -1, "artsCharacterId": -1},
        "synchroCharacterIds": [],
    })
}

fn values(p: &Player, keys: &Value) -> Value {
    let mut out = Vec::new();
    for key in keys
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        match p.kv(key) {
            Some(value) => out.push(json!({"keyname": key, "value": value})),
            None => tracing::debug!("no value for {key}"),
        }
    }
    out.into()
}

fn categories(req: &Value) -> impl Iterator<Item = i16> {
    let list = req["dataVersionCategories"]
        .as_array()
        .into_iter()
        .flatten();
    list.filter_map(|c| i16::try_from(c.as_i64()?).ok())
}

fn snapshot(p: &Player, master: &Master, req: &Value) -> Result<Vec<u8>> {
    let mut out = Map::new();
    for category in categories(req) {
        let (field, value) = match category {
            cat::EQUIPMENT => ("userEquipments", equips::list(p)),
            cat::CREATE_UNIT => ("userCharacter", units(p)),
            cat::CREATE_SUPPORT => ("userSupports", supports::list(p, master)),
            cat::KVS => ("kvsValues", values(p, &req["valueKeys"])),
            cat::PARTY => ("UserParty", party(p)),
            cat::AVATAR => ("avatar", avatar()),
            cat::FAVORITE => ("userFavoriteCharacterId", p.favorite.into()),
            cat::FAVORITE_SUPPORT => (
                "userFavoriteSupportId",
                p.favorite_support.unwrap_or(NO_SUPPORT).into(),
            ),
            _ => match COUNTED.iter().find(|(c, _)| *c == category) {
                Some((_, field)) => (*field, counts(p, category)),
                None => continue,
            },
        };
        out.insert(field.into(), value);
    }
    Ok(gzip(&pb_encode("APIProto.GetItemsMessage", &out.into())?))
}

pub fn items(c: &mut Ctx, req: &Value) -> Result<Reply> {
    if req["page"].as_i64().unwrap_or(1) <= 1 || !c.cache.contains_key(CACHED) {
        c.cache
            .insert(CACHED.into(), snapshot(c.player, c.master, req)?);
        for category in categories(req) {
            c.player.stale.remove(&category);
        }
    }
    Ok(paged("itemList", &c.cache[CACHED], req))
}

pub fn points(p: &Player) -> Result<Vec<u8>> {
    Ok(gzip(&pb_encode(
        "APIProto.GetUserItemAndPointMessage",
        &json!({
            "zeny": p.zeny,
            "stone": {"paidStone": p.paid_stone, "freeStone": p.free_stone},
            "skipticket": [{"itemId": 0, "itemNum": p.count(cat::SKIP_TICKET, 0)}],
        }),
    )?))
}

fn stamina() -> Value {
    json!({"currentStamina": 100, "maxStamina": 100, "healingInterval": 5, "nextHealingTime": 0,
           "currentSubtank": 9999, "healingCount": 0, "maxHealingCount": 5})
}

pub fn check_new_day(c: &mut Ctx) -> Reply {
    let day = now_ms() / DAY_MS;
    if day != c.player.last_day {
        c.player.last_day = day;
        c.player.login_count += 1;
        gacha::new_day(c.player, c.master);
    }
    Reply::Ok(json!({
        "newDay": 0,
        "totalLoginCount": c.player.login_count,
        "continuousLoginCount": 1,
        "firstLoginBonusItem": {"loginBonusFirstId": -1},
        "staminaInfo": stamina(),
    }))
}

pub fn notices(p: &Player) -> Value {
    json!({"friendCount": p.friend_requests.len()})
}

pub fn home(p: &mut Player) -> Reply {
    let plans = plans::statuses(p);
    Reply::Ok(json!({
        "missionPlanStatusList": plans,
        "userStatus": {"playerId": p.friend_code(), "playerName": p.name, "sparkingPoint": 0, "zlv": 1},
        "staminaInfo": stamina(),
        "notificationStatus": notices(p),
        "tournamentSetId": -1,
        "inSessionAnniversaryEventFlg": 0,
        "guildId": -1,
        "timeZone": "UTC",
        "gvgSeasonId": -1,
        "dispenserSeriesId": -1,
        "invasionSeasonId": -1,
    }))
}

pub fn set_value(p: &mut Player, kv: &Value) {
    if let (Some(k), Some(v)) = (kv["keyname"].as_str(), kv["value"].as_str()) {
        p.kvs.insert(k.into(), v.into());
        p.bump(cat::KVS);
    }
}
