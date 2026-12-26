use crate::proto::schema::pb;
use crate::proto::to_bytes;
use anyhow::{Context, Result, bail};
use flate2::{Compression, write::GzEncoder};
use serde_json::Value;
use std::io::Write;

pub fn gzip(data: &[u8]) -> Vec<u8> {
    let mut e = GzEncoder::new(Vec::new(), Compression::default());
    e.write_all(data).expect("in-memory write");
    e.finish().expect("in-memory finish")
}

fn varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn scalar(out: &mut Vec<u8>, ty: &str, v: &Value) -> Result<()> {
    match ty {
        "float" => out.extend((v.as_f64().unwrap_or(0.0) as f32).to_le_bytes()),
        "double" => out.extend(v.as_f64().unwrap_or(0.0).to_le_bytes()),
        "string" => {
            let s = v.as_str().unwrap_or("");
            varint(out, s.len() as u64);
            out.extend(s.as_bytes());
        }
        "bytes" => {
            let b = to_bytes(v)?;
            varint(out, b.len() as u64);
            out.extend(b);
        }
        _ if pb(ty).is_some() => {
            let b = pb_encode(ty, v)?;
            varint(out, b.len() as u64);
            out.extend(b);
        }
        _ => {
            let n = match v {
                Value::Bool(b) => *b as i64,
                Value::Number(n) => n.as_i64().context("not an i64")?,
                other => bail!("expected integer, got {other}"),
            };
            varint(out, n as u64);
        }
    }
    Ok(())
}

pub fn pb_encode(name: &str, v: &Value) -> Result<Vec<u8>> {
    let fields = pb(name).with_context(|| format!("unknown protobuf type {name}"))?;
    let mut out = Vec::new();
    if let Some(o) = v.as_object() {
        for k in o.keys() {
            if !fields.iter().any(|f| &f.name == k) {
                bail!("{name} has no field {k}");
            }
        }
    }
    for f in fields {
        let val = &v[f.name.as_str()];
        if val.is_null() {
            continue;
        }
        let one = std::slice::from_ref(val);
        let items: &[Value] = match val {
            Value::Array(a) if f.repeated => a,
            _ => one,
        };
        for i in items {
            varint(&mut out, (f.tag as u64) << 3 | (f.wire & 7) as u64);
            scalar(&mut out, &f.ty, i).with_context(|| format!("{name}.{}", f.name))?;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Map, json};

    struct Cur<'a>(&'a [u8]);

    impl<'a> Cur<'a> {
        fn varint(&mut self) -> Result<u64> {
            let mut v = 0u64;
            for s in (0..70).step_by(7) {
                let b = *self.0.first().context("eof")?;
                self.0 = &self.0[1..];
                v |= ((b & 0x7f) as u64).checked_shl(s).unwrap_or(0);
                if b & 0x80 == 0 {
                    return Ok(v);
                }
            }
            bail!("varint too long")
        }

        fn take(&mut self, n: usize) -> Result<&'a [u8]> {
            if self.0.len() < n {
                bail!("eof");
            }
            let (a, b) = self.0.split_at(n);
            self.0 = b;
            Ok(a)
        }
    }

    fn pb_decode(name: &str, bytes: &[u8]) -> Result<Value> {
        let fields = pb(name).with_context(|| format!("unknown protobuf type {name}"))?;
        let mut out = Map::new();
        let mut c = Cur(bytes);
        while !c.0.is_empty() {
            let key = c.varint()?;
            let (tag, wire) = ((key >> 3) as u32, key & 7);
            let f = fields.iter().find(|f| f.tag == tag);
            let ty = f.map(|f| f.ty.as_str()).unwrap_or("");
            let v: Value = match wire {
                0 => {
                    let n = c.varint()? as i64;
                    if ty == "bool" {
                        (n != 0).into()
                    } else {
                        n.into()
                    }
                }
                1 => f64::from_le_bytes(c.take(8)?.try_into()?).into(),
                5 => f32::from_le_bytes(c.take(4)?.try_into()?).into(),
                2 => {
                    let n = c.varint()? as usize;
                    let b = c.take(n)?;
                    match ty {
                        "string" => String::from_utf8_lossy(b).into_owned().into(),
                        t if pb(t).is_some() => pb_decode(t, b)?,
                        _ => crate::proto::b64(b),
                    }
                }
                w => bail!("{name}: wire type {w}"),
            };
            let Some(f) = f else { continue };
            if f.repeated {
                out.entry(f.name.clone())
                    .or_insert_with(|| Value::Array(Vec::new()))
                    .as_array_mut()
                    .expect("repeated")
                    .push(v);
            } else {
                out.insert(f.name.clone(), v);
            }
        }
        Ok(Value::Object(out))
    }

    #[test]
    fn gasha_info_roundtrip() {
        let v = json!({"gashaInfos": [
            {"gashaPackId": 300, "gashaSeriesId": 5, "startDashFlag": true},
            {"gashaPackId": 301, "guaranteeItem": {"remainCount": 9, "itemType": 1}}
        ], "zenkaiGashaDiscount": false});
        let b = pb_encode("APIProto.GetGashaInfoMessage", &v).unwrap();
        assert_eq!(pb_decode("APIProto.GetGashaInfoMessage", &b).unwrap(), v);
    }

    #[test]
    fn negative_int_is_ten_bytes() {
        let b = pb_encode("APIProto.UserItem", &json!({"itemId": -1})).unwrap();
        assert_eq!(b.len(), 11);
    }
}
