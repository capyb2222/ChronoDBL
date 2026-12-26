use serde_json::Value;
use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Request,
    Response,
    Struct,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ty {
    U8,
    I16,
    I32,
    I64,
    Str,
    Bytes(usize),
    List(Box<Ty>),
    Obj(String),
}

#[derive(Debug)]
pub struct Message {
    pub name: String,
    pub kind: Kind,
    pub cmd: Option<i16>,
    pub fields: Vec<(String, Ty)>,
}

#[derive(Debug)]
pub struct PbField {
    pub name: String,
    pub tag: u32,
    pub ty: String,
    pub repeated: bool,
    pub wire: u8,
}

fn parse_ty(s: &str) -> Ty {
    match s {
        "u8" => Ty::U8,
        "i16" => Ty::I16,
        "i32" => Ty::I32,
        "i64" => Ty::I64,
        "str" => Ty::Str,
        _ if s.starts_with('[') => Ty::List(Box::new(parse_ty(&s[1..s.len() - 1]))),
        _ if s.starts_with("bytes:") => Ty::Bytes(s[6..].parse().expect("byte count")),
        _ => Ty::Obj(s.to_string()),
    }
}

static MESSAGES: LazyLock<HashMap<String, Message>> = LazyLock::new(|| {
    let raw: serde_json::Map<String, Value> =
        serde_json::from_str(include_str!("schema.json")).expect("schema.json");
    raw.into_iter()
        .map(|(name, v)| {
            let m = Message {
                kind: match v["kind"].as_str() {
                    Some("request") => Kind::Request,
                    Some("response") => Kind::Response,
                    _ => Kind::Struct,
                },
                cmd: v["cmd"].as_i64().map(|c| c as i16),
                fields: v["fields"]
                    .as_array()
                    .expect("fields")
                    .iter()
                    .map(|f| {
                        let ty = parse_ty(f[1].as_str().expect("type"));
                        (f[0].as_str().expect("field").to_string(), ty)
                    })
                    .collect(),
                name: name.clone(),
            };
            (name, m)
        })
        .collect()
});

static PB: LazyLock<HashMap<String, Vec<PbField>>> = LazyLock::new(|| {
    let raw: serde_json::Map<String, Value> =
        serde_json::from_str(include_str!("pb_schema.json")).expect("pb_schema.json");
    raw.into_iter()
        .map(|(name, v)| {
            let fields = v
                .as_array()
                .expect("pb fields")
                .iter()
                .map(|f| PbField {
                    name: f[0].as_str().unwrap().to_string(),
                    tag: f[1].as_u64().unwrap() as u32,
                    ty: f[2].as_str().unwrap().to_string(),
                    repeated: f[3] == 1,
                    wire: f[4].as_u64().unwrap() as u8,
                })
                .collect();
            (name, fields)
        })
        .collect()
});

static BY_CMD: LazyLock<HashMap<(bool, Kind, i16), &'static Message>> = LazyLock::new(|| {
    MESSAGES
        .values()
        .filter(|m| !m.name.ends_with("ErrorResponse"))
        .filter_map(|m| Some(((m.name.starts_with("Scream.Login."), m.kind, m.cmd?), m)))
        .collect()
});

pub fn message(name: &str) -> Option<&'static Message> {
    MESSAGES.get(name)
}

pub fn pb(name: &str) -> Option<&'static [PbField]> {
    PB.get(name).map(Vec::as_slice)
}

pub fn by_cmd(login: bool, kind: Kind, cmd: i16) -> Option<&'static Message> {
    BY_CMD.get(&(login, kind, cmd)).copied()
}
