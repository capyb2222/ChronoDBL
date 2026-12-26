use crate::app::{App, Event};
use crate::clock::now_ms;
use crate::codec::{MAX_PACKET_SIZE, Packet};
use crate::data::player::Player;
use crate::hex;
use crate::net::handlers::{self, Cache, Ctx, Reply};
use crate::net::lobby::{Line, Push, Seat};
use crate::net::{bots, friends, online};
use crate::proto::{Kind, Message, by_cmd, decode_request, encode_response};
use crate::rules::REFUSED;
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio_rustls::TlsAcceptor;

const FIRST_UID: i64 = 100_000_001;
const NOT_LINKED: i16 = 1003;
const SECRETS: [&str; 4] = ["code", "token", "tokenSecret", "screamGpgsToken"];

#[derive(Clone, Copy, PartialEq)]
pub enum Role {
    Login,
    Game,
}

struct Session {
    role: Role,
    at_home: bool,
    server: Ipv4Addr,
    line: Line,
    guid: Option<String>,
    cache: Cache,
}

impl Session {
    fn new(app: &App, role: Role, line: Line, peer: SocketAddr, here: SocketAddr) -> Self {
        let config = &app.config;
        let at_home = peer.ip().is_loopback() || peer.ip() == here.ip();
        let server = match here.ip() {
            _ if at_home => config.server.public_address,
            IpAddr::V4(ip) => config.friends.address.unwrap_or(ip),
            IpAddr::V6(_) => config.server.public_address,
        };
        Self {
            role,
            at_home,
            server,
            line,
            guid: None,
            cache: Cache::new(),
        }
    }
}

fn short(m: &Message) -> &str {
    m.name.rsplit('.').next().unwrap_or(&m.name)
}

fn guid_of(v: &Value) -> Result<String> {
    use base64::Engine;
    let b = base64::engine::general_purpose::STANDARD.decode(v.as_str().context("bytes")?)?;
    Ok(hex::encode(&b))
}

fn login(app: &App, at_home: bool, name: &str, req: &Value) -> Result<(i16, Value)> {
    let guid = match name {
        "RequestLoginRequest" => guid_of(&req["guid"])?,
        "RequestLoginIdRequest" => guid_of(&req["newGuid"])?,
        _ if name.starts_with("RequestUserInfoWith") => return Ok((NOT_LINKED, Value::Null)),
        _ => return Ok((0, json!({}))),
    };
    let mut st = app.lock();
    if at_home
        && app.config.server.single_player
        && let Some(name) = st.adopt(&guid)?
    {
        tracing::info!("moved the save to a new install");
        app.say(Event::Moved(name));
    }
    let next = st
        .players
        .values()
        .map(|p| p.uid + 1)
        .max()
        .unwrap_or(FIRST_UID);
    let mut created = false;
    let count = st.players.len();
    let player = st.players.entry(guid.clone()).or_insert_with(|| {
        created = true;
        let mut p = Player::create(&guid, next, &app.config.new_player);
        p.remote = !at_home;
        if count > 0 {
            p.name = format!("{} {}", p.name, count + 1);
        }
        p
    });
    let uid = player.uid;
    if created {
        let p = player.clone();
        st.store.save(&p)?;
        tracing::info!(uid, "created player");
        app.say(Event::Created(p.name));
    }
    if name == "RequestLoginIdRequest" {
        return Ok((
            0,
            json!({"uid": uid, "regionId": app.config.client.region, "languageId": app.config.client.language}),
        ));
    }
    let token: [u8; 16] = rand::random();
    st.tokens.insert(hex::encode(&token), guid);
    Ok((
        0,
        json!({
            "uid": uid,
            "agentEndPoint": {"address": app.config.server.public_address.octets(), "port": app.config.server.game_port},
            "token": token,
        }),
    ))
}

fn game(
    app: &App,
    session: &mut Session,
    req_msg: &Message,
    res_msg: Option<&Message>,
    req: &Value,
) -> Result<Option<(i16, Value)>> {
    let name = short(req_msg);
    let master = app.master();
    let mut st = app.lock();
    if name == "HelloRequest" {
        let token = guid_of(&req["guid"])?;
        st.leave(&session.line);
        session.guid = st.tokens.get(&token).cloned();
        let player = session.guid.as_ref().and_then(|g| st.players.get(g));
        if let Some((guid, uid)) = player.map(|p| (p.guid.clone(), p.uid)) {
            app.say(Event::Joined(st.name(&guid)));
            let seat = Seat {
                guid,
                uid,
                line: session.line.clone(),
                server: session.server,
            };
            st.join(seat, session.at_home);
        }
    }
    let guid = session.guid.clone().context("no session")?;
    let mut player = st.players.get(&guid).cloned().context("no player")?;
    let before = serde_json::to_value(&player)?;
    if name == "HelloRequest" {
        player.last_seen = now_ms();
    }
    let reply = match name {
        "RequestTurnRequest" => {
            let [turn, _] = app.relay.invite(player.uid, session.server);
            Some(Reply::Ok(json!({"turnServer": turn})))
        }
        "RequestTurnExRequest" | "RequestTurnWithRegionRequest" => {
            let [turn, second] = app.relay.invite(player.uid, session.server);
            Some(Reply::Ok(json!({"turnServer": turn, "secondStun": second})))
        }
        _ => {
            let mut reply = st.lobby.handle(player.uid, name, req);
            if reply.is_none() {
                reply = friends::handle(&mut st, &master, &mut player, name, req)?;
            }
            if reply.is_none() {
                reply = bots::handle(&st, &app.config.bots, &master, &mut player, name, req);
            }
            reply.or_else(|| online::people(&st, &player, name, req))
        }
    };
    match (name, &reply) {
        ("AcceptFriendMatchRequest", Some(Reply::Ok(guest))) => {
            let guest = st.players.values().find(|p| guest["uid"] == p.uid);
            let guest = guest.map_or(String::new(), |p| p.name.clone());
            app.say(Event::Matched(player.name.clone(), guest));
        }
        ("GetResultFriendBattleRequest", _) => st.lobby.finish(player.uid),
        _ => {}
    }
    let mut ctx = Ctx {
        cache: &mut session.cache,
        player: &mut player,
        master: &master,
        client: &app.config.client,
        events: &app.events,
    };
    let reply = match reply {
        Some(reply) => reply,
        None => handlers::handle(&mut ctx, name, req)?,
    };
    let (status, mut body) = match reply {
        Reply::Ok(v) => (0, v),
        Reply::Fail(code) => return Ok(Some((code, Value::Null))),
        Reply::Later => return Ok(None),
        Reply::Default => {
            if !matches!(name, "CheckAliveRequest" | "LoginUserRequest") {
                tracing::warn!("UNHANDLED {name} {}", clip(req));
            }
            (0, json!({}))
        }
    };
    if let Some(m) = res_msg {
        handlers::fill_defaults(m, req, Some(&player), &mut body);
    }
    if serde_json::to_value(&player)? != before {
        st.store.save(&player)?;
    }
    player.touched.clear();
    st.players.insert(guid, player);
    Ok(Some((status, body)))
}

fn clip(v: &Value) -> String {
    let mut v = v.clone();
    for name in SECRETS {
        if let Some(secret) = v.get_mut(name) {
            *secret = "hidden".into();
        }
    }
    let s = v.to_string();
    s.chars().take(400).collect()
}

fn respond(app: &App, session: &mut Session, body: &[u8]) -> Result<Option<Vec<u8>>> {
    let is_login = session.role == Role::Login;
    let (h, m, req) = decode_request(is_login, body)?;
    let Some(m) = m else {
        bail!("unknown command {} ({} bytes)", h.cmd, body.len());
    };
    let res = by_cmd(is_login, Kind::Response, h.cmd);
    tracing::info!(cmd = h.cmd, "{} {}", short(m), clip(&req));
    let answer = if is_login {
        let (status, mut v) = login(app, session.at_home, short(m), &req)?;
        if let Some(res) = res.filter(|_| status == 0) {
            handlers::fill_defaults(res, &req, None, &mut v);
        }
        Some((status, v))
    } else {
        game(app, session, m, res, &req).unwrap_or_else(|e| {
            tracing::error!("{} failed: {e:#}", short(m));
            app.say(Event::Failed(short(m).trim_end_matches("Request").into()));
            Some((REFUSED, Value::Null))
        })
    };
    let (Some((status, value)), Some(res)) = (answer, res) else {
        return Ok(None);
    };
    let out = encode_response(res, h.timestamp, status, &value)?;
    if out.len() > MAX_PACKET_SIZE {
        bail!(
            "{} response is {} bytes, over the client limit",
            short(m),
            out.len()
        );
    }
    Ok(Some(out))
}

async fn talk(
    app: &App,
    session: &mut Session,
    tls: TlsAcceptor,
    tcp: TcpStream,
    mut pushes: UnboundedReceiver<Push>,
) -> Result<()> {
    tcp.set_nodelay(true)?;
    let mut s = tls.accept(tcp).await.context("tls")?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        while let Some((packet, used)) = Packet::decode(&buf)? {
            buf.drain(..used);
            let body = packet.unwrap_body()?;
            match respond(app, session, &body) {
                Ok(Some(out)) => {
                    s.write_all(&Packet::new(out).encode()).await?;
                    s.flush().await?;
                }
                Ok(None) => {}
                Err(e) => tracing::error!("{e:#} | {}", hex::encode(&body)),
            }
        }
        tokio::select! {
            n = s.read(&mut chunk) => match n? {
                0 => return Ok(()),
                n => buf.extend_from_slice(&chunk[..n]),
            },
            Some(push) = pushes.recv() => {
                tracing::info!(status = push.status, "PUSH {} {}", push.name, clip(&push.body));
                s.write_all(&Packet::new(push.encode()?).encode()).await?;
                s.flush().await?;
            }
        }
    }
}

pub async fn serve(app: Arc<App>, role: Role, tls: TlsAcceptor, listener: TcpListener) {
    loop {
        let Ok((tcp, peer)) = listener.accept().await else {
            continue;
        };
        let (app, tls) = (app.clone(), tls.clone());
        tokio::spawn(async move {
            let tag = if role == Role::Login { "login" } else { "game" };
            tracing::info!(%peer, "{tag} connected");
            let (line, pushes) = unbounded_channel();
            let here = tcp.local_addr().unwrap_or(peer);
            let mut session = Session::new(&app, role, line, peer, here);
            let ended = talk(&app, &mut session, tls, tcp, pushes).await;
            let mut st = app.lock();
            if let Some(guid) = st.leave(&session.line) {
                app.say(Event::Left(st.name(&guid)));
            }
            drop(st);
            match ended {
                Ok(()) => tracing::info!(%peer, "{tag} closed"),
                Err(e) => tracing::warn!(%peer, "{tag} ended: {e:#}"),
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    #[test]
    fn everyone_gets_an_address_that_reaches_this_server() {
        let mut config = Config::sample();
        let saves = std::env::temp_dir().join(format!("legends-{:016x}", rand::random::<u64>()));
        config.paths.players = saves.clone();
        config.emulator.enabled = false;
        let mut app = App::new(config, unbounded_channel().0).unwrap();
        let seen = |app: &App, peer: &str, here: &str| {
            let at = |ip: &str| SocketAddr::new(ip.parse().unwrap(), 1);
            let s = Session::new(app, Role::Game, unbounded_channel().0, at(peer), at(here));
            (s.at_home, s.server.to_string())
        };
        let own = (true, "10.0.2.2".to_string());
        assert_eq!(seen(&app, "127.0.0.1", "127.0.0.1"), own);
        assert_eq!(seen(&app, "192.168.1.5", "192.168.1.5"), own);
        let friend = (false, "100.64.0.1".to_string());
        assert_eq!(seen(&app, "100.64.0.9", "100.64.0.1"), friend);
        app.config.friends.address = Some(Ipv4Addr::new(203, 0, 113, 4));
        let outside = (false, "203.0.113.4".to_string());
        assert_eq!(seen(&app, "198.51.100.7", "192.168.1.5"), outside);
        std::fs::remove_dir_all(saves).unwrap();
    }
    use tokio::sync::mpsc::unbounded_channel;

    #[test]
    fn a_google_account_is_never_linked_and_its_code_is_not_logged() {
        let mut config = Config::sample();
        let saves = std::env::temp_dir().join(format!("legends-{:016x}", rand::random::<u64>()));
        config.paths.players = saves.clone();
        config.emulator.enabled = false;
        let app = App::new(config, unbounded_channel().0).unwrap();
        let req = json!({"romRegion": 1, "code": "4/abc"});
        let answer = login(&app, true, "RequestUserInfoWithGPGSRequest", &req).unwrap();
        assert_eq!(answer, (NOT_LINKED, Value::Null));
        assert!(app.lock().players.is_empty());
        assert_eq!(clip(&req), r#"{"code":"hidden","romRegion":1}"#);
        std::fs::remove_dir_all(saves).unwrap();
    }
}
