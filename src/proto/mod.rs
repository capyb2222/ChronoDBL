mod message;
mod pb;
mod schema;

pub use message::{decode_request, encode_response};
pub use pb::{gzip, pb_encode};
pub use schema::{Kind, Message, Ty, by_cmd, message};

use base64::Engine;
use serde_json::Value;

pub fn b64(bytes: &[u8]) -> Value {
    Value::String(base64::engine::general_purpose::STANDARD.encode(bytes))
}

pub(crate) fn to_bytes(v: &Value) -> anyhow::Result<Vec<u8>> {
    Ok(match v {
        Value::Null => Vec::new(),
        Value::String(s) => base64::engine::general_purpose::STANDARD.decode(s)?,
        Value::Array(a) => a.iter().map(|x| x.as_i64().unwrap_or(0) as u8).collect(),
        other => anyhow::bail!("expected bytes, got {other}"),
    })
}
