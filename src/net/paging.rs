use crate::net::handlers::{Ctx, Reply};
use crate::proto::b64;
use crate::rules::REFUSED;
use serde_json::{Value, json};

pub const PAGE: usize = 4000;

pub fn paged(field: &str, blob: &[u8], req: &Value) -> Reply {
    let page = req["page"].as_i64().unwrap_or(1).max(1);
    let last = blob.len().div_ceil(PAGE).max(1) as i64;
    let start = ((page - 1) as usize * PAGE).min(blob.len());
    let end = (start + PAGE).min(blob.len());
    Reply::Ok(json!({
        "page": page,
        "pageSize": PAGE,
        "lastPage": last,
        field: b64(&blob[start..end]),
    }))
}

pub fn split(c: &mut Ctx, field: &str, blob: Vec<u8>) -> Reply {
    let key = format!("{:016x}", rand::random::<u64>());
    let first = b64(&blob[..blob.len().min(PAGE)]);
    let total = blob.len().div_ceil(PAGE).max(1);
    if total > 1 {
        c.cache.clear();
        c.cache.insert(key.clone(), blob);
    }
    Reply::Ok(json!({"keyId": key, "totalPage": total, field: first}))
}

pub fn cached(c: &Ctx, req: &Value) -> Reply {
    let page = req["page"].as_u64().unwrap_or(0) as usize;
    let part = req["keyId"]
        .as_str()
        .and_then(|k| c.cache.get(k))
        .and_then(|b| b.chunks(PAGE).nth(page));
    match part {
        Some(p) => Reply::Ok(json!({"cacheData": b64(p)})),
        None => Reply::Fail(REFUSED),
    }
}
