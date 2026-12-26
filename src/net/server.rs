use crate::app::{App, Event};
use crate::codec::{MAX_PACKET_SIZE, Packet};
use crate::data::player::Player;
use crate::hex;
use crate::net::handlers::{self, Ctx, Reply};
use crate::proto::{Kind, Message, by_cmd, decode_request, encode_response};
use crate::rules::REFUSED;
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsAcceptor;

const FIRST_UID: i64 = 100_000_001;
const NOT_LINKED: i16 = 1003;
const SECRETS: [&str; 4] = ["code", "token", "tokenSecret", "screamGpgsToken"];

#[derive(Clone, Copy, PartialEq)]
pub enum Role {
    Login,
    Game,
}

fn short(m: &Message) -> &str {
    m.name.rsplit('.').next().unwrap_or(&m.name)
}

fn guid_of(v: &Value) -> Result<String> {
    use base64::Engine;
    let b = base64::engine::general_purpose::STANDARD.decode(v.as_str().context("bytes")?)?;
    Ok(hex::encode(&b))
}

fn login(app: &App, name: &str, req: &Value) -> Result<(i16, Value)> {
    let guid = match name {
        "RequestLoginRequest" => guid_of(&req["guid"])?,
        "RequestLoginIdRequest" => guid_of(&req["newGuid"])?,
        _ if name.starts_with("RequestUserInfoWith") => return Ok((NOT_LINKED, Value::Null)),
        _ => return Ok((0, json!({}))),
    };
    let mut st = app.lock();
    if app.config.server.single_player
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
    let player = st.players.entry(guid.clone()).or_insert_with(|| {
        created = true;
        Player::create(&guid, next, &app.config.new_player)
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
    session: &mut Option<String>,
    req_msg: &Message,
    res_msg: &Message,
    req: &Value,
) -> Result<(i16, Value)> {
    let name = short(req_msg);
    let master = app.master();
    let mut st = app.lock();
    if name == "HelloRequest" {
        let token = guid_of(&req["guid"])?;
        *session = st.tokens.get(&token).cloned();
        if let Some(guid) = session {
            st.join(guid);
            app.say(Event::Joined(st.name(guid)));
        }
    }
    let guid = session.clone().context("no session")?;
    let mut player = st.players.get(&guid).cloned().context("no player")?;
    let before = serde_json::to_value(&player)?;
    let mut ctx = Ctx {
        cache: &mut st.cache,
        player: &mut player,
        master: &master,
        client: &app.config.client,
        events: &app.events,
    };
    let (status, mut body) = match handlers::handle(&mut ctx, name, req)? {
        Reply::Ok(v) => (0, v),
        Reply::Fail(code) => return Ok((code, Value::Null)),
        Reply::Default => {
            if !matches!(name, "CheckAliveRequest" | "LoginUserRequest") {
                tracing::warn!("UNHANDLED {name} {}", clip(req));
            }
            (0, json!({}))
        }
    };
    handlers::fill_defaults(res_msg, req, Some(&player), &mut body);
    if serde_json::to_value(&player)? != before {
        st.store.save(&player)?;
    }
    player.touched.clear();
    st.players.insert(guid, player);
    Ok((status, body))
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

fn respond(app: &App, role: Role, session: &mut Option<String>, body: &[u8]) -> Result<Vec<u8>> {
    let is_login = role == Role::Login;
    let (h, m, req) = decode_request(is_login, body)?;
    let Some(m) = m else {
        bail!("unknown command {} ({} bytes)", h.cmd, body.len());
    };
    let res = by_cmd(is_login, Kind::Response, h.cmd).context("no response type")?;
    tracing::info!(cmd = h.cmd, "{} {}", short(m), clip(&req));
    let (status, value) = if is_login {
        let (status, mut v) = login(app, short(m), &req)?;
        if status == 0 {
            handlers::fill_defaults(res, &req, None, &mut v);
        }
        (status, v)
    } else {
        game(app, session, m, res, &req).unwrap_or_else(|e| {
            tracing::error!("{} failed: {e:#}", short(m));
            app.say(Event::Failed(short(m).trim_end_matches("Request").into()));
            (REFUSED, Value::Null)
        })
    };
    let out = encode_response(res, h.timestamp, status, &value)?;
    if out.len() > MAX_PACKET_SIZE {
        bail!(
            "{} response is {} bytes, over the client limit",
            short(m),
            out.len()
        );
    }
    Ok(out)
}

async fn session(
    app: &App,
    role: Role,
    tls: TlsAcceptor,
    tcp: TcpStream,
    who: &mut Option<String>,
) -> Result<()> {
    tcp.set_nodelay(true)?;
    let mut s = tls.accept(tcp).await.context("tls")?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        while let Some((packet, used)) = Packet::decode(&buf)? {
            buf.drain(..used);
            let body = packet.unwrap_body()?;
            match respond(app, role, who, &body) {
                Ok(out) => {
                    s.write_all(&Packet::new(out).encode()).await?;
                    s.flush().await?;
                }
                Err(e) => tracing::error!("{e:#} | {}", hex::encode(&body)),
            }
        }
        let n = s.read(&mut chunk).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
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
            let mut who = None;
            let ended = session(&app, role, tls, tcp, &mut who).await;
            if let Some(guid) = who {
                let mut st = app.lock();
                st.leave(&guid);
                app.say(Event::Left(st.name(&guid)));
            }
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
    use tokio::sync::mpsc::unbounded_channel;

    #[test]
    fn a_google_account_is_never_linked_and_its_code_is_not_logged() {
        let mut config = Config::sample();
        let saves = std::env::temp_dir().join(format!("legends-{:016x}", rand::random::<u64>()));
        config.paths.players = saves.clone();
        config.emulator.enabled = false;
        let app = App::new(config, unbounded_channel().0).unwrap();
        let req = json!({"romRegion": 1, "code": "4/abc"});
        let answer = login(&app, "RequestUserInfoWithGPGSRequest", &req).unwrap();
        assert_eq!(answer, (NOT_LINKED, Value::Null));
        assert!(app.lock().players.is_empty());
        assert_eq!(clip(&req), r#"{"code":"hidden","romRegion":1}"#);
        std::fs::remove_dir_all(saves).unwrap();
    }
}
