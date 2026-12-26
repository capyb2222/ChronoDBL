use crate::net::handlers::Reply;
use crate::proto::{encode_response, message, to_bytes};
use anyhow::{Context, Result};
use rand::Rng;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::net::Ipv4Addr;
use tokio::sync::mpsc::UnboundedSender;

const BUSY: i16 = 9;
const WRONG_CODE: i16 = 1004;
const HOST: u8 = 1;
const GUEST: u8 = 0;
const RELAYED: u8 = 3;
const DELIVERED: u8 = 0;
const NOT_DELIVERED: u8 = 1;

pub struct Push {
    pub name: &'static str,
    pub status: i16,
    pub body: Value,
}

impl Push {
    pub fn encode(&self) -> Result<Vec<u8>> {
        let m = message(&format!("Scream.Api.{}", self.name)).context("unknown push")?;
        encode_response(m, 0, self.status, &self.body)
    }
}

pub type Line = UnboundedSender<Push>;

pub struct Seat {
    pub guid: String,
    pub uid: i64,
    pub line: Line,
    pub server: Ipv4Addr,
}

struct Wait {
    host: i64,
    reply: &'static str,
}

#[derive(Default)]
pub struct Lobby {
    seats: Vec<Seat>,
    codes: HashMap<i64, String>,
    waiting: HashMap<i64, Wait>,
    pairs: HashMap<i64, i64>,
}

const CODE_DIGITS: u32 = 16;

fn is_loopback(address: &Value) -> bool {
    let bytes = to_bytes(address).unwrap_or_default();
    <[u8; 4]>::try_from(bytes).is_ok_and(|ip| Ipv4Addr::from(ip).is_loopback())
}

fn new_code() -> String {
    let first = 10u64.pow(CODE_DIGITS - 1);
    rand::rng().random_range(first..first * 10).to_string()
}

impl Lobby {
    pub fn join(&mut self, seat: Seat) {
        self.seats.push(seat);
    }

    pub fn leave(&mut self, line: &Line) -> Option<String> {
        let at = self.seats.iter().position(|s| s.line.same_channel(line))?;
        let seat = self.seats.remove(at);
        if self.seat(seat.uid).is_none() {
            self.codes.remove(&seat.uid);
            self.withdraw(seat.uid);
            self.turn_away(seat.uid);
        }
        Some(seat.guid)
    }

    pub fn is_online(&self, guid: &str) -> bool {
        self.seats.iter().any(|s| s.guid == guid)
    }

    fn seat(&self, uid: i64) -> Option<&Seat> {
        self.seats.iter().rev().find(|s| s.uid == uid)
    }

    fn push(&self, uid: i64, name: &'static str, status: i16, body: Value) -> bool {
        let push = Push { name, status, body };
        self.seat(uid).is_some_and(|s| s.line.send(push).is_ok())
    }

    fn code(&mut self, host: i64) -> String {
        if let Some(code) = self.codes.get(&host) {
            return code.clone();
        }
        let mut code = new_code();
        while self.codes.values().any(|c| *c == code) {
            code = new_code();
        }
        self.codes.insert(host, code.clone());
        code
    }

    fn part(&mut self, uid: i64) -> Option<i64> {
        let other = self.pairs.remove(&uid)?;
        self.pairs.remove(&other);
        Some(other)
    }

    fn withdraw(&mut self, uid: i64) {
        let host = self.waiting.remove(&uid).map(|w| w.host);
        if let Some(other) = host.or_else(|| self.part(uid)) {
            let body = json!({"uid": uid});
            self.push(other, "FriendMatchCanceledResponse", 0, body);
        }
    }

    fn turn_away(&mut self, host: i64) {
        let guests = self.waiting.iter().filter(|(_, w)| w.host == host);
        for guest in guests.map(|(uid, _)| *uid).collect::<Vec<_>>() {
            self.refuse(guest);
        }
    }

    fn refuse(&mut self, guest: i64) {
        if let Some(wait) = self.waiting.remove(&guest) {
            self.push(guest, wait.reply, BUSY, Value::Null);
        }
    }

    fn knock(&mut self, guest: i64, host: i64, flag: &Value, reply: &'static str) -> Reply {
        let busy = self.waiting.values().any(|w| w.host == host) || self.pairs.contains_key(&host);
        if guest == host {
            return Reply::Fail(WRONG_CODE);
        }
        self.withdraw(guest);
        let body = json!({"uid": guest, "flag": flag});
        if busy || !self.push(host, "FriendMatchRequestResponse", 0, body) {
            return Reply::Fail(BUSY);
        }
        self.waiting.insert(guest, Wait { host, reply });
        Reply::Later
    }

    fn accept(&mut self, host: i64, guest: i64) -> Reply {
        let Some(wait) = self.waiting.remove(&guest).filter(|w| w.host == host) else {
            return Reply::Fail(BUSY);
        };
        self.pairs.insert(host, guest);
        self.pairs.insert(guest, host);
        let body = json!({"uid": host, "controlling": GUEST});
        self.push(guest, wait.reply, 0, body);
        Reply::Ok(json!({"uid": guest, "controling": HOST}))
    }

    fn deliver(&mut self, from: i64, req: &Value) -> Reply {
        let code = self.code(from);
        let to = req["uids"].as_array().into_iter().flatten();
        let results: Vec<u8> = to
            .map(|uid| {
                let body = json!({"from": from, "token": code, "flag": req["flag"]});
                let uid = uid.as_i64().unwrap_or(-1);
                match self.push(uid, "FriendMatchTokenReceivedResponse", 0, body) {
                    true => DELIVERED,
                    false => NOT_DELIVERED,
                }
            })
            .collect();
        Reply::Ok(json!({"results": results}))
    }

    fn introduce(&self, from: i64, req: &Value, name: &'static str) -> Reply {
        let Some(seat) = self.opponent(from, req) else {
            return Reply::Fail(BUSY);
        };
        let mut info = req["myPeerInfo"].clone();
        for candidate in info["candidates"].as_array_mut().into_iter().flatten() {
            let address = &candidate["connectionAddress"]["address"];
            if is_loopback(address) || candidate["candType"] == RELAYED {
                candidate["connectionAddress"]["address"] = json!(seat.server.octets());
            }
        }
        let body = json!({"from": from, "opponentPeerInfo": info});
        self.push(seat.uid, name, 0, body);
        Reply::Ok(json!({}))
    }

    fn opponent(&self, from: i64, req: &Value) -> Option<&Seat> {
        let to = req["uid"].as_i64()?;
        self.pairs.get(&from).filter(|other| **other == to)?;
        self.seat(to)
    }

    pub fn finish(&mut self, uid: i64) {
        self.part(uid);
    }

    pub fn handle(&mut self, uid: i64, name: &str, req: &Value) -> Option<Reply> {
        let other = req["uid"].as_i64().unwrap_or(-1);
        Some(match name {
            "CreateFriendMatchTokenRequest" => {
                self.withdraw(uid);
                self.turn_away(uid);
                self.codes.remove(&uid);
                Reply::Ok(json!({"token": self.code(uid)}))
            }
            "GetCurrentFriendMatchTokenRequest" => {
                self.finish(uid);
                Reply::Ok(json!({"token": self.code(uid)}))
            }
            "InvalidateFriendMatchTokenRequest" => {
                self.codes.remove(&uid);
                Reply::Ok(json!({}))
            }
            "RequestFriendMatchRequest" => {
                let code = req["token"].as_str().unwrap_or_default().trim();
                let host = self.codes.iter().find(|(_, c)| *c == code);
                match host.map(|(host, _)| *host) {
                    Some(host) => self.knock(uid, host, &req["flag"], "RequestFriendMatchResponse"),
                    None => Reply::Fail(WRONG_CODE),
                }
            }
            "RequestDirectFriendMatchRequest" => {
                let host = req["to"].as_i64().unwrap_or(-1);
                let reply = "RequestDirectFriendMatchResponse";
                self.knock(uid, host, &req["flag"], reply)
            }
            "AcceptFriendMatchRequest" => self.accept(uid, other),
            "DenyFriendMatchRequest" => {
                if self.waiting.get(&other).is_some_and(|w| w.host == uid) {
                    self.refuse(other);
                }
                Reply::Ok(json!({}))
            }
            "CancelFriendMatchRequest" | "CancelMatchingRequest" => {
                self.withdraw(uid);
                Reply::Ok(json!({}))
            }
            "DeliverFriendMatchTokenRequest" => self.deliver(uid, req),
            "SendPeerInfoRequest" => self.introduce(uid, req, "RecvPeerInfoResponse"),
            "SendPeerInfoExRequest" => self.introduce(uid, req, "RecvPeerInfoExResponse"),
            "SendMessageRequest" => {
                if let Some(seat) = self.opponent(uid, req) {
                    let body = json!({"from": uid, "message": req["message"]});
                    self.push(seat.uid, "RecvMessageResponse", 0, body);
                }
                Reply::Later
            }
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

    const FAR: Ipv4Addr = Ipv4Addr::new(100, 64, 0, 1);

    fn sit(lobby: &mut Lobby, uid: i64) -> (Line, UnboundedReceiver<Push>) {
        let (line, inbox) = unbounded_channel();
        lobby.join(Seat {
            guid: uid.to_string(),
            uid,
            line: line.clone(),
            server: FAR,
        });
        (line, inbox)
    }

    fn ask(lobby: &mut Lobby, uid: i64, name: &str, req: Value) -> Result<Value, i16> {
        match lobby.handle(uid, &format!("{name}Request"), &req).unwrap() {
            Reply::Ok(v) => Ok(v),
            Reply::Fail(code) => Err(code),
            Reply::Later => Ok(Value::Null),
            Reply::Default => panic!("no answer"),
        }
    }

    fn knock(lobby: &mut Lobby, uid: i64, code: &Value) -> Result<Value, i16> {
        let req = json!({"token": code, "flag": 5});
        ask(lobby, uid, "RequestFriendMatch", req)
    }

    fn heard(inbox: &mut UnboundedReceiver<Push>) -> (&'static str, i16, Value) {
        let push = inbox.try_recv().unwrap();
        push.encode().unwrap();
        (push.name, push.status, push.body)
    }

    #[test]
    fn codes_fill_the_entry_box_of_the_game() {
        for _ in 0..100 {
            let code = new_code();
            assert!(code.len() == 16 && code.bytes().all(|b| b.is_ascii_digit()));
        }
    }

    #[test]
    fn a_code_brings_two_players_together() {
        let mut l = Lobby::default();
        let (_a, mut host) = sit(&mut l, 1);
        let (_b, mut guest) = sit(&mut l, 2);
        let (_c, mut third) = sit(&mut l, 3);
        let code = ask(&mut l, 1, "CreateFriendMatchToken", json!({})).unwrap()["token"].clone();
        assert_eq!(knock(&mut l, 2, &json!("nope")), Err(WRONG_CODE));
        assert_eq!(knock(&mut l, 1, &code), Err(WRONG_CODE));
        assert_eq!(knock(&mut l, 2, &code), Ok(Value::Null));
        assert_eq!(
            heard(&mut host),
            (
                "FriendMatchRequestResponse",
                0,
                json!({"uid": 2, "flag": 5})
            )
        );
        assert_eq!(knock(&mut l, 3, &code), Err(BUSY));
        assert!(guest.try_recv().is_err());
        assert!(ask(&mut l, 3, "AcceptFriendMatch", json!({"uid": 9})).is_err());
        let hosted = ask(&mut l, 1, "AcceptFriendMatch", json!({"uid": 2})).unwrap();
        assert_eq!(hosted, json!({"uid": 2, "controling": 1}));
        assert_eq!(
            heard(&mut guest),
            (
                "RequestFriendMatchResponse",
                0,
                json!({"uid": 1, "controlling": 0})
            )
        );

        let candidate = |kind, address: [u8; 4]| {
            json!({"candidateId": 1, "priority": 1, "candType": kind,
                   "connectionAddress": {"address": address, "port": 7},
                   "relAddress": {"address": [0, 0, 0, 0], "port": 0}})
        };
        let info = json!({"iceUflag": [1, 2, 3, 4], "icePwd": [], "secondPort": 0,
                          "candidates": [candidate(0, [10, 0, 2, 2]), candidate(1, [127, 0, 0, 1]),
                                         candidate(3, [10, 0, 2, 2])]});
        ask(&mut l, 2, "SendMessage", json!({"uid": 1, "message": 8})).unwrap();
        assert_eq!(heard(&mut host).2, json!({"from": 2, "message": 8}));
        let req = json!({"uid": 2, "myPeerInfo": info});
        assert!(ask(&mut l, 3, "SendPeerInfo", req.clone()).is_err());
        ask(&mut l, 1, "SendPeerInfo", req).unwrap();
        let (name, _, body) = heard(&mut guest);
        let sent = &body["opponentPeerInfo"]["candidates"];
        assert_eq!(name, "RecvPeerInfoResponse");
        assert_eq!(
            sent[0]["connectionAddress"]["address"],
            json!([10, 0, 2, 2])
        );
        for moved in [&sent[1], &sent[2]] {
            assert_eq!(moved["connectionAddress"]["address"], json!(FAR.octets()));
        }

        l.finish(1);
        assert_eq!(knock(&mut l, 3, &code), Ok(Value::Null));
        heard(&mut host);
        ask(&mut l, 1, "DenyFriendMatch", json!({"uid": 3})).unwrap();
        assert_eq!(heard(&mut third).1, BUSY);
    }

    #[test]
    fn leaving_tells_whoever_is_waiting() {
        let mut l = Lobby::default();
        let (first, mut host) = sit(&mut l, 1);
        let (guest_line, mut guest) = sit(&mut l, 2);
        let code = ask(&mut l, 1, "CreateFriendMatchToken", json!({})).unwrap()["token"].clone();
        knock(&mut l, 2, &code).unwrap();
        heard(&mut host);
        ask(&mut l, 2, "CancelFriendMatch", json!({})).unwrap();
        assert_eq!(heard(&mut host).0, "FriendMatchCanceledResponse");
        knock(&mut l, 2, &code).unwrap();
        heard(&mut host);

        let (second, _again) = sit(&mut l, 1);
        assert_eq!(l.leave(&first), Some("1".into()));
        assert!(l.is_online("1") && guest.try_recv().is_err());
        l.leave(&second);
        assert!(!l.is_online("1"));
        assert_eq!(heard(&mut guest).1, BUSY);
        assert_eq!(knock(&mut l, 2, &code), Err(WRONG_CODE));
        assert!(l.leave(&second).is_none());
        l.leave(&guest_line);
    }

    #[test]
    fn invites_reach_players_who_are_online() {
        let mut l = Lobby::default();
        let _host = sit(&mut l, 1);
        let (_line, mut friend) = sit(&mut l, 2);
        let req = json!({"uids": [2, 7], "flag": 0});
        let sent = ask(&mut l, 1, "DeliverFriendMatchToken", req).unwrap();
        assert_eq!(sent["results"], json!([DELIVERED, NOT_DELIVERED]));
        let (name, _, body) = heard(&mut friend);
        assert_eq!(name, "FriendMatchTokenReceivedResponse");
        assert_eq!(knock(&mut l, 2, &body["token"]), Ok(Value::Null));
        let direct = json!({"to": 7, "flag": 0});
        assert_eq!(
            ask(&mut l, 2, "RequestDirectFriendMatch", direct),
            Err(BUSY)
        );
    }
}
