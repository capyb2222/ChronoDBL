use crate::app::State;
use crate::data::master::Master;
use crate::data::player::Player;
use crate::net::handlers::Reply;
use crate::net::online::card;
use anyhow::Result;
use serde_json::{Value, json};
use std::collections::BTreeSet;

const NOBODY: i16 = 18200;
const ALREADY_FRIENDS: i16 = 18213;
const NO_REQUEST: i16 = 18214;
const NOT_FRIENDS: i16 = 18217;

type Outcome = std::result::Result<(), i16>;

fn check(ok: bool, code: i16) -> Outcome {
    if ok { Ok(()) } else { Err(code) }
}

fn ask(me: &mut Player, other: &mut Player) -> Outcome {
    check(!me.friends.contains(&other.uid), ALREADY_FRIENDS)?;
    if me.friend_requests.contains(&other.uid) {
        return approve(me, other);
    }
    other.friend_requests.insert(me.uid);
    Ok(())
}

fn approve(me: &mut Player, other: &mut Player) -> Outcome {
    reject(me, other)?;
    other.friend_requests.remove(&me.uid);
    me.friends.insert(other.uid);
    other.friends.insert(me.uid);
    Ok(())
}

fn reject(me: &mut Player, other: &mut Player) -> Outcome {
    check(me.friend_requests.remove(&other.uid), NO_REQUEST)
}

fn dissolve(me: &mut Player, other: &mut Player) -> Outcome {
    check(me.friends.remove(&other.uid), NOT_FRIENDS)?;
    other.friends.remove(&me.uid);
    Ok(())
}

fn cards(state: &State, master: &Master, uids: &BTreeSet<i64>) -> Vec<Value> {
    let known = state.players.values().filter(|p| uids.contains(&p.uid));
    let mut known: Vec<&Player> = known.collect();
    known.sort_by_key(|p| p.uid);
    known.into_iter().map(|p| card(state, master, p)).collect()
}

fn find<'a>(state: &'a State, me: &Player, code: &str) -> Option<&'a Player> {
    let others = || state.players.values().filter(|p| p.uid != me.uid);
    if let Some(p) = others().find(|p| p.friend_code() == code) {
        return Some(p);
    }
    let mut old = others().filter(|p| p.old_friend_code() == code);
    old.next().filter(|_| old.next().is_none())
}

fn search(state: &State, master: &Master, me: &Player, code: &str) -> Reply {
    match find(state, me, code.trim()) {
        Some(p) => Reply::Ok(json!({"userInfo": card(state, master, p)})),
        None => Reply::Fail(NOBODY),
    }
}

pub fn handle(
    state: &mut State,
    master: &Master,
    me: &mut Player,
    name: &str,
    req: &Value,
) -> Result<Option<Reply>> {
    let act = match name {
        "GetFriendListRequest" => {
            let list = cards(state, master, &me.friends);
            return Ok(Some(Reply::Ok(json!({"friendList": list}))));
        }
        "GetRequestListRequest" => {
            let list = cards(state, master, &me.friend_requests);
            return Ok(Some(Reply::Ok(json!({"requestList": list}))));
        }
        "SearchUserRequest" => {
            let code = req["friendCode"].as_str().unwrap_or_default();
            return Ok(Some(search(state, master, me, code)));
        }
        "SendFriendRequestRequest" => ask,
        "ApproveFriendRequestRequest" => approve,
        "RejectFriendRequestRequest" => reject,
        "DissolveFriendRequest" => dissolve,
        _ => return Ok(None),
    };
    let uid = req["otherUserId"].as_i64().filter(|uid| *uid != me.uid);
    let other = state.players.values_mut().find(|p| Some(p.uid) == uid);
    let Some(other) = other else {
        return Ok(Some(Reply::Fail(NOBODY)));
    };
    Ok(Some(match act(me, other) {
        Ok(()) => {
            state.store.save(other)?;
            Reply::Ok(json!({}))
        }
        Err(code) => Reply::Fail(code),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::config::Config;
    use tokio::sync::mpsc::unbounded_channel;

    struct Pair {
        app: App,
    }

    impl Drop for Pair {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.app.config.paths.players);
        }
    }

    impl Pair {
        fn new() -> Self {
            let mut config = Config::sample();
            let folder = format!("legends-{:016x}", rand::random::<u64>());
            config.paths.players = std::env::temp_dir().join(folder);
            config.emulator.enabled = false;
            let app = App::new(config, unbounded_channel().0).unwrap();
            for uid in [1, 2] {
                let guid = uid.to_string();
                let p = Player::create(&guid, uid, &app.config.new_player);
                app.lock().players.insert(guid, p);
            }
            Self { app }
        }

        fn say(&self, uid: i64, name: &str, req: Value) -> Result<Value, i16> {
            let mut state = self.app.lock();
            let mut me = state.players[&uid.to_string()].clone();
            let name = format!("{name}Request");
            let reply = handle(&mut state, &self.app.master(), &mut me, &name, &req);
            state.players.insert(me.guid.clone(), me);
            match reply.unwrap().unwrap() {
                Reply::Ok(v) => Ok(v),
                Reply::Fail(code) => Err(code),
                _ => panic!("no answer to {name}"),
            }
        }

        fn to(&self, uid: i64, name: &str, other: i64) -> Result<Value, i16> {
            self.say(uid, name, json!({"otherUserId": other}))
        }

        fn list(&self, uid: i64, what: &str) -> Vec<i64> {
            let answer = self.say(uid, &format!("Get{what}List"), json!({})).unwrap();
            let list = answer.as_object().unwrap().values().next().unwrap();
            let list = list.as_array().unwrap().iter();
            list.map(|p| p["userId"].as_i64().unwrap()).collect()
        }
    }

    #[test]
    fn players_find_each_other_and_become_friends() {
        let g = Pair::new();
        let found = |code: &str| g.say(1, "SearchUser", json!({"friendCode": code}));
        assert_eq!(found("00000002").unwrap()["userInfo"]["userId"], 2);
        assert_eq!(found("00000001"), Err(NOBODY));
        assert_eq!(found("00000009"), Err(NOBODY));
        assert_eq!(g.to(2, "ApproveFriendRequest", 1), Err(NO_REQUEST));
        for _ in 0..2 {
            g.to(1, "SendFriendRequest", 2).unwrap();
        }
        assert_eq!(g.list(2, "Request"), [1]);
        assert!(g.list(1, "Friend").is_empty() && g.list(1, "Request").is_empty());
        g.to(2, "ApproveFriendRequest", 1).unwrap();
        assert_eq!(
            (g.list(1, "Friend"), g.list(2, "Friend")),
            (vec![2], vec![1])
        );
        assert!(g.list(2, "Request").is_empty());
        assert_eq!(g.to(1, "SendFriendRequest", 2), Err(ALREADY_FRIENDS));
        g.to(1, "DissolveFriend", 2).unwrap();
        assert!(g.list(1, "Friend").is_empty() && g.list(2, "Friend").is_empty());
        assert_eq!(g.to(2, "DissolveFriend", 1), Err(NOT_FRIENDS));
    }

    #[test]
    fn an_id_from_before_friends_is_found_while_it_fits_one_player() {
        let g = Pair::new();
        let found = || g.say(1, "SearchUser", json!({"friendCode": "10000000"}));
        let add = |uid: i64| {
            let guid = uid.to_string();
            let p = Player::create(&guid, uid, &g.app.config.new_player);
            g.app.lock().players.insert(guid, p);
        };
        assert_eq!(found(), Err(NOBODY));
        add(100000002);
        assert_eq!(found().unwrap()["userInfo"]["userId"], 100000002);
        add(100000003);
        assert_eq!(found(), Err(NOBODY));
    }

    #[test]
    fn a_request_can_be_turned_down_or_answered_with_another() {
        let g = Pair::new();
        g.to(1, "SendFriendRequest", 2).unwrap();
        g.to(2, "RejectFriendRequest", 1).unwrap();
        assert!(g.list(2, "Request").is_empty() && g.list(2, "Friend").is_empty());
        g.to(1, "SendFriendRequest", 2).unwrap();
        g.to(2, "SendFriendRequest", 1).unwrap();
        assert_eq!(
            (g.list(1, "Friend"), g.list(2, "Friend")),
            (vec![2], vec![1])
        );
        assert_eq!(g.to(1, "SendFriendRequest", 1), Err(NOBODY));
        assert_eq!(g.to(1, "SendFriendRequest", 9), Err(NOBODY));
    }
}
