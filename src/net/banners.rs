use crate::app::Event;
use crate::data::cat;
use crate::net::handlers::{Ctx, Reply};
use crate::net::paging::paged;
use crate::proto::{gzip, pb_encode};
use crate::rules::gacha;
use anyhow::Result;
use serde_json::{Value, json};
use time::OffsetDateTime;

pub fn infos(c: &Ctx, req: &Value, message: &str, only: Option<&[i32]>) -> Result<Reply> {
    let list = gacha::infos(c.player, c.master, only, OffsetDateTime::now_utc());
    let blob = gzip(&pb_encode(message, &json!({"gashaInfos": list}))?);
    Ok(paged("gashaInfoList", &blob, req))
}

pub fn start_dash(c: &Ctx, req: &Value) -> Result<Reply> {
    let list = gacha::infos(c.player, c.master, None, OffsetDateTime::now_utc());
    let windows: Vec<Value> = list
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| {
            let id = i["gashaSeriesId"].as_i64()? as i32;
            let (begin, end) = gacha::start_dash_window(c.player, c.master.series.get(&id)?)?;
            Some(json!({"gashaPackId": i["gashaPackId"], "gashaSeriesId": id,
                        "beginDate": begin, "endDate": end}))
        })
        .collect();
    let v = json!({"gashaInfoList": windows});
    let blob = gzip(&pb_encode("APIProto.GetStartDashGashaInfoMessage", &v)?);
    Ok(paged("gashaInfoList", &blob, req))
}

pub fn zenkai(c: &Ctx, req: &Value) -> Result<Reply> {
    let list = gacha::infos(c.player, c.master, None, OffsetDateTime::now_utc());
    let zenkai: Vec<Value> = list
        .as_array()
        .into_iter()
        .flatten()
        .filter(|i| {
            let id = i["gashaSeriesId"].as_i64().unwrap_or(0) as i32;
            c.master.series.get(&id).is_some_and(|s| s.kind == 0)
        })
        .map(|i| {
            json!({"gashaPackId": i["gashaPackId"], "gashaSeriesId": i["gashaSeriesId"],
                   "currentDrawCount": i["currentDrawCount"]})
        })
        .collect();
    let v = json!({"gashaInfoList": zenkai});
    let blob = gzip(&pb_encode("APIProto.GetZenkaiGashaInfoMessage", &v)?);
    Ok(paged("gashaInfoList", &blob, req))
}

pub fn pull(c: &mut Ctx, req: &Value) -> Result<gacha::Pull, i16> {
    let id = req["gashaId"].as_i64().unwrap_or(0) as i32;
    let out = gacha::execute(
        c.player,
        c.master,
        id,
        OffsetDateTime::now_utc(),
        &mut rand::rng(),
    );
    match &out {
        Ok(p) => {
            let names: Vec<String> = p
                .rewards
                .iter()
                .map(|r| {
                    let id = r["item"]["itemId"].as_i64().unwrap_or(0) as i32;
                    if r["item"]["categoryId"] == cat::SUPPORT_SHARD {
                        let item = c.master.support_items.get(&id);
                        let who = item.and_then(|i| c.master.supporters.get(&i.support));
                        return who.map_or(id.to_string(), |s| s.name.clone());
                    }
                    let ch = c.master.characters.get(&id);
                    ch.map_or(id.to_string(), |m| format!("{} {}", m.rank(), m.name))
                })
                .collect();
            tracing::info!(
                pack = id,
                cc = c.player.count(cat::STONE, 0),
                "PULL {}",
                names.join(", ")
            );
            let series = c
                .master
                .packs
                .get(&id)
                .and_then(|p| c.master.series.get(&p.series));
            let _ = c.events.send(Event::Summoned {
                banner: series.map_or(String::new(), |s| s.name.clone()),
                drops: p.rewards.len(),
                crystals: c.player.count(cat::STONE, 0),
            });
        }
        Err(e) => tracing::warn!(pack = id, code = e, "pull refused"),
    }
    out
}
