use crate::app::Event;
use crate::clock::now_ms;
use crate::config::Client;
use crate::data::cat;
use crate::data::master::Master;
use crate::data::player::Player;
use crate::net::paging::{PAGE, cached, paged, split};
use crate::net::{account, banners, online};
use crate::proto::{Message, Ty, b64, gzip, pb_encode};
use crate::rules::{self, equips, growth, party, plans, supports};
use anyhow::Result;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use tokio::sync::mpsc::UnboundedSender;

pub enum Reply {
    Ok(Value),
    Fail(i16),
    Default,
    Later,
}

pub type Cache = HashMap<String, Vec<u8>>;

pub struct Ctx<'a> {
    pub cache: &'a mut Cache,
    pub player: &'a mut Player,
    pub master: &'a Master,
    pub client: &'a Client,
    pub events: &'a UnboundedSender<Event>,
}

fn reply(out: Result<Value, i16>) -> Reply {
    match out {
        Ok(v) => Reply::Ok(v),
        Err(code) => Reply::Fail(code),
    }
}

pub fn handle(c: &mut Ctx, name: &str, req: &Value) -> Result<Reply> {
    Ok(match name {
        "CheckAliveRequest" => Reply::Default,
        "HelloRequest" => Reply::Ok(json!({"uid": c.player.uid})),
        "CreateUserRequest" | "LoginUserRequest" => Reply::Default,
        "GetUserCodeRequest" => Reply::Ok(
            json!({"playerId": c.player.friend_code(), "friendCode": c.player.friend_code()}),
        ),
        "GetVersionRequest" => Reply::Ok(json!({
            "masterCdnVersion": c.client.master_version,
            "assetVersion": c.client.asset_version,
            "androidRomVersion": c.client.rom_version,
            "iosRomVersion": c.client.rom_version,
        })),
        "GetDataVersionRequest" => Reply::Ok(json!({
            "versions": c.player.versions_json(None),
            "storyModeStatusVersionValue": {"version": 1, "cacheEnableFlg": 0},
        })),
        "GetItemsProtoRequest" => account::items(c, req)?,
        "GetUserItemAndPointProtoRequest" => paged("items", &account::points(c.player)?, req),
        "CheckNewDayRequest" => account::check_new_day(c),
        "GetHomeInfoRequest" => account::home(c.player),
        "GetNotificationStatusRequest" => {
            Reply::Ok(json!({"notificationStatus": account::notices(c.player)}))
        }
        "GetStampStatusRequest" => {
            Reply::Ok(json!({"missionPlanStatusList": plans::statuses(c.player)}))
        }
        "SetMissionPlanRequest" => {
            let id = req["missionPlanId"].as_i64().unwrap_or(0) as i32;
            match plans::select(c.player, id) {
                Some(end) => Reply::Ok(json!({"missionPlanEndDate": end})),
                None => Reply::Fail(rules::REFUSED),
            }
        }
        "GetMissionPlanStatusProtoRequest" => paged("resultInfo", &plans::detail(c.player)?, req),
        "SetValueRequest" => {
            account::set_value(c.player, req);
            Reply::Ok(json!({}))
        }
        "SetValueReservedRequest" => {
            for kv in req["keyValueSet"].as_array().into_iter().flatten() {
                account::set_value(c.player, kv);
            }
            Reply::Ok(json!({}))
        }
        "GetGashaInfoProtoRequest" => banners::infos(c, req, "APIProto.GetGashaInfoMessage", None)?,
        "GetGashaInfoByIdProtoRequest" => {
            let ids: Vec<i32> = req["gashaSeriesIdList"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_i64().map(|v| v as i32))
                .collect();
            banners::infos(c, req, "APIProto.GetGashaInfoByIdMessage", Some(&ids))?
        }
        "GetZenkaiGashaInfoProtoRequest" => banners::zenkai(c, req)?,
        "GetStartDashGashaInfoProtoRequest" => banners::start_dash(c, req)?,
        "ExecuteGashaBulkRequest" => match banners::pull(c, req) {
            Ok(p) => {
                let v = json!({
                    "gashaRewardList": p.rewards,
                    "bonusItemList": p.bonus,
                    "consumeItem": p.consumed,
                    "userDataVersion": c.player.versions_json(Some(&c.player.touched)),
                });
                split(c, "gashaResult", gzip(v.to_string().as_bytes()))
            }
            Err(code) => Reply::Fail(code),
        },
        "GetSplittedCacheDataRequest" => cached(c, req),
        "GetGashaItemHistoryRequest" => {
            let v = json!({"histories": c.player.history});
            split(c, "gashaItemHistory", gzip(v.to_string().as_bytes()))
        }
        "UpdateUserNameRequest" => online::rename(c.player, req),
        "RatingTopInfoProtoRequest" => online::top(c)?,
        "GetRatingRewardProtoRequest" => online::rewards(c, req)?,
        "GetFriendBattleInfoRequest" => online::record(),
        "GetOnlineBattleStatusRequest" | "GetOnlineBattleHistoryProtoRequest" => {
            Reply::Ok(json!({}))
        }
        "PlayFriendBattleRequest" => online::start(req),
        "GetResultFriendBattleRequest" => online::result(),
        "GetPersonalMessageRequest" => Reply::Ok(json!({"messageId": -1})),
        "SetCheckResourceVersionFlgRequest" => Reply::Ok(json!({})),
        "UpdateFavoriteCharacterRequest" => {
            c.player.favorite = req["characterId"]
                .as_i64()
                .map_or(c.player.favorite, |id| id as i32);
            c.player.bump(cat::FAVORITE);
            Reply::Ok(json!({}))
        }
        "ExecuteGashaRequest" => match banners::pull(c, req) {
            Ok(p) => Reply::Ok(json!({
                "gashaRewardList": p.rewards,
                "bonusItemList": p.bonus,
                "consumeItem": p.consumed,
            })),
            Err(code) => Reply::Fail(code),
        },
        "ExecuteTrainingProtoRequest" => match growth::train(c.player, c.master, req) {
            Ok(v) => split(
                c,
                "resultInfo",
                gzip(&pb_encode("APIProto.ExecuteTrainingMessage", &v)?),
            ),
            Err(code) => Reply::Fail(code),
        },
        "BoostArtsRequest" => reply(growth::boost(c.player, c.master, req, &mut rand::rng())),
        "UpdatePartyInfoRequest" => reply(party::save(c.player, &req["partyInfo"])),
        "UpdateMainPartyRequest" => {
            let id = req["partyId"].as_i64().unwrap_or(-1);
            reply(party::select(c.player, id))
        }
        "UpdateSupportDeckInfoRequest" => reply(supports::save_deck(c.player, &req["deckInfo"])),
        "UpdateFavoriteSupportRequest" => reply(supports::set_favorite(c.player, req)),
        "UpdateSupportVisualRequest" => reply(supports::set_visual(c.player, c.master, req)),
        "GetUserEquipmentByIdRequest" => Reply::Ok(equips::by_id(c.player, req)),
        "SetEquipmentLockFlagRequest" => reply(equips::lock(c.player, req)),
        "SellEquipmentRequest" => reply(equips::sell(c.player, c.master, req)),
        "GetGivenEquipmentListProtoRequest" => {
            let seen: BTreeSet<i32> = c.player.equips.values().map(|e| e.id).collect();
            let list = pb_encode(
                "APIProto.GetGivenEquipmentListMessage",
                &json!({"equipmentIdList": seen}),
            )?;
            paged("equipmentIdList", &gzip(&list), req)
        }
        _ => return Ok(Reply::Default),
    })
}

pub fn fill_defaults(m: &Message, req: &Value, player: Option<&Player>, v: &mut Value) {
    if !v.is_object() {
        *v = json!({});
    }
    let has = |n: &str| m.fields.iter().any(|(f, _)| f == n);
    let paged = has("lastPage") || has("totalPage");
    for (field, ty) in &m.fields {
        if !v[field.as_str()].is_null() {
            continue;
        }
        let d = match field.as_str() {
            "common" => {
                let versions = player.map_or(Vec::new(), |p| p.versions_json(Some(&p.touched)));
                json!({"serverTime": now_ms(), "userDataVersion": versions})
            }
            "page" => json!(req["page"].as_i64().unwrap_or(1)),
            "pageSize" => json!(PAGE),
            "lastPage" => json!(1),
            _ if paged && *ty == Ty::List(Box::new(Ty::U8)) => b64(&gzip(&[])),
            _ => continue,
        };
        v[field.as_str()] = d;
    }
}
