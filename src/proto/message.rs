use crate::codec::{ByteStringReader, ByteStringWriter, decode_vlong, encode_vlong};
use crate::proto::schema::{Kind, Message, Ty, by_cmd, message};
use crate::proto::to_bytes;
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Map, Value};

#[derive(Debug, Clone, Copy)]
pub struct Header {
    pub cmd: i16,
    pub timestamp: i64,
}

fn int(v: &Value) -> Result<i64> {
    match v {
        Value::Null => Ok(0),
        Value::Bool(b) => Ok(*b as i64),
        Value::Number(n) => n.as_i64().ok_or_else(|| anyhow!("not an i64: {n}")),
        other => bail!("expected integer, got {other}"),
    }
}

fn write(w: &mut ByteStringWriter, ty: &Ty, v: &Value) -> Result<()> {
    match ty {
        Ty::U8 => {
            w.write_byte(int(v)? as u8);
        }
        Ty::I16 => {
            w.write_short_le(i16::try_from(int(v)?)?);
        }
        Ty::I32 => {
            w.write_int_le(i32::try_from(int(v)?)?);
        }
        Ty::I64 => {
            w.write_long_le(int(v)?);
        }
        Ty::Str => {
            let s = v.as_str().unwrap_or("");
            encode_vlong(w, s.len() as i64);
            w.write_bytes(s.as_bytes());
        }
        Ty::Bytes(n) => {
            let mut b = to_bytes(v)?;
            b.resize(*n, 0);
            w.write_bytes(&b);
        }
        Ty::List(inner) if **inner == Ty::U8 => {
            let b = to_bytes(v)?;
            encode_vlong(w, b.len() as i64);
            w.write_bytes(&b);
        }
        Ty::List(inner) => {
            let empty = Vec::new();
            let items = v.as_array().unwrap_or(&empty);
            encode_vlong(w, items.len() as i64);
            for i in items {
                write(w, inner, i)?;
            }
        }
        Ty::Obj(name) => write_fields(w, message(name).context("unknown struct")?, v)?,
    }
    Ok(())
}

fn write_fields(w: &mut ByteStringWriter, m: &Message, v: &Value) -> Result<()> {
    if let Some(o) = v.as_object() {
        for k in o.keys() {
            if !m.fields.iter().any(|(n, _)| n == k) {
                bail!("{} has no field {k}", m.name);
            }
        }
    }
    for (name, ty) in &m.fields {
        write(w, ty, &v[name.as_str()]).with_context(|| format!("{}.{name}", m.name))?;
    }
    Ok(())
}

fn read(r: &mut ByteStringReader, ty: &Ty) -> Result<Value> {
    Ok(match ty {
        Ty::U8 => r.read_byte()?.into(),
        Ty::I16 => r.read_short_le()?.into(),
        Ty::I32 => r.read_int_le()?.into(),
        Ty::I64 => r.read_long_le()?.into(),
        Ty::Str => {
            let n = decode_vlong(r)? as usize;
            String::from_utf8_lossy(r.read_bytes(n)?)
                .into_owned()
                .into()
        }
        Ty::Bytes(n) => crate::proto::b64(r.read_bytes(*n)?),
        Ty::List(inner) => {
            let n = decode_vlong(r)?.max(0) as usize;
            if **inner == Ty::U8 {
                crate::proto::b64(r.read_bytes(n)?)
            } else {
                let mut items = Vec::new();
                for _ in 0..n {
                    items.push(read(r, inner)?);
                }
                Value::Array(items)
            }
        }
        Ty::Obj(name) => read_fields(r, message(name).context("unknown struct")?)?,
    })
}

fn read_fields(r: &mut ByteStringReader, m: &Message) -> Result<Value> {
    let mut out = Map::new();
    for (name, ty) in &m.fields {
        let v = read(r, ty).with_context(|| format!("{}.{name}", m.name))?;
        out.insert(name.clone(), v);
    }
    Ok(Value::Object(out))
}

#[cfg(test)]
fn decode_fields(m: &Message, bytes: &[u8]) -> Result<Value> {
    read_fields(&mut ByteStringReader::new(bytes), m)
}

pub fn encode_response(m: &Message, timestamp: i64, status: i16, v: &Value) -> Result<Vec<u8>> {
    if m.kind != Kind::Response {
        bail!("{} is not a response", m.name);
    }
    let mut w = ByteStringWriter::new();
    w.write_short_le(m.cmd.context("no cmd")?)
        .write_long_le(timestamp)
        .write_short_le(status);
    if status == 0 {
        write_fields(&mut w, m, v)?;
    }
    Ok(w.into_bytes())
}

#[cfg(test)]
fn encode_request(m: &Message, timestamp: i64, v: &Value) -> Result<Vec<u8>> {
    let mut w = ByteStringWriter::new();
    w.write_short_le(m.cmd.context("no cmd")?)
        .write_long_le(timestamp);
    write_fields(&mut w, m, v)?;
    Ok(w.into_bytes())
}

pub fn decode_request(
    login: bool,
    body: &[u8],
) -> Result<(Header, Option<&'static Message>, Value)> {
    let mut r = ByteStringReader::new(body);
    let header = Header {
        cmd: r.read_short_le()?,
        timestamp: r.read_long_le()?,
    };
    let m = by_cmd(login, Kind::Request, header.cmd);
    let v = match m {
        Some(m) => {
            let v = read_fields(&mut r, m)?;
            if r.remaining() != 0 {
                bail!("{}: {} trailing bytes", m.name, r.remaining());
            }
            v
        }
        None => Value::Null,
    };
    Ok((header, m, v))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_message_roundtrips_with_defaults() {
        for login in [false, true] {
            for cmd in i16::MIN..=i16::MAX {
                if let Some(m) = by_cmd(login, Kind::Request, cmd) {
                    let b = encode_request(m, 7, &Value::Null).unwrap();
                    let (h, d, v) = decode_request(login, &b).unwrap();
                    assert_eq!((h.cmd, h.timestamp), (cmd, 7));
                    assert_eq!(encode_request(d.unwrap(), 7, &v).unwrap(), b);
                }
                if let Some(m) = by_cmd(login, Kind::Response, cmd) {
                    let b = encode_response(m, 7, 0, &Value::Null).unwrap();
                    decode_fields(m, &b[12..]).unwrap();
                }
            }
        }
    }

    #[test]
    fn gasha_request_layout() {
        let m = message("Scream.Api.ExecuteGashaRequest").unwrap();
        let b = encode_request(m, 1, &json!({"gashaId": 2, "nonce": 3})).unwrap();
        assert_eq!(b[..2], 4688i16.to_le_bytes());
        assert_eq!(b.len(), 2 + 8 + 4 + 8);
    }

    #[test]
    fn unknown_fields_are_rejected() {
        let m = message("Scream.Api.HelloResponse").unwrap();
        assert!(encode_response(m, 0, 0, &json!({"uidd": 1})).is_err());
    }
}
