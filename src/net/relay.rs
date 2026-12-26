use crate::config::Config;
use crate::hex;
use crate::net::stun::{self, Request};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::net::UdpSocket;
use tokio::task::AbortHandle;
use tokio::time::{interval, sleep};

const DATAGRAM: usize = 2048;
const CHANNEL_HEADER: usize = 4;
const FIRST_CHANNEL: u16 = 0x4000;
const LAST_CHANNEL: u16 = 0x7FFF;
const LONGEST: u32 = 600;
const REMEMBER: Duration = Duration::from_secs(600);
const SWEEP: Duration = Duration::from_secs(15);
const PAUSE: Duration = Duration::from_millis(5);

const UNAUTHORIZED: u16 = 401;
const FORBIDDEN: u16 = 403;
const NO_ROUTE: u16 = 437;
const BAD_REQUEST: u16 = 400;
const FULL: u16 = 508;

struct User {
    uid: i64,
    password: String,
    server: Ipv4Addr,
    seen: HashMap<SocketAddrV4, Instant>,
}

struct Peer {
    asked: SocketAddrV4,
    actual: SocketAddrV4,
    channel: Option<u16>,
    known: bool,
}

struct Route {
    owner: String,
    socket: Arc<UdpSocket>,
    port: u16,
    until: Instant,
    peers: Vec<Peer>,
    carrier: AbortHandle,
}

impl Drop for Route {
    fn drop(&mut self) {
        self.carrier.abort();
    }
}

impl Route {
    fn permit(&mut self, address: SocketAddrV4, known: bool) -> &mut Peer {
        let at = self.peers.iter().position(|p| p.asked == address);
        let at = at.unwrap_or_else(|| {
            self.peers.push(Peer {
                asked: address,
                actual: address,
                channel: None,
                known,
            });
            self.peers.len() - 1
        });
        self.peers[at].known |= known;
        &mut self.peers[at]
    }

    fn channel_from(&mut self, from: SocketAddrV4) -> Option<u16> {
        let exact = |p: &Peer| p.actual == from || p.asked == from;
        let moved = |p: &Peer| p.channel.is_some() && p.asked.ip() == from.ip();
        let at = self.peers.iter().position(exact);
        let at = at.or_else(|| self.peers.iter().position(moved))?;
        self.peers[at].actual = from;
        self.peers[at].channel
    }
}

#[derive(Default)]
struct Table {
    users: HashMap<String, User>,
    routes: HashMap<SocketAddrV4, Route>,
}

impl Table {
    fn knows(&self, peer: SocketAddrV4, asking: &str) -> bool {
        let others = self.users.iter().filter(|(name, _)| *name != asking);
        others
            .filter_map(|(_, user)| user.seen.get(&peer))
            .any(|at| at.elapsed() < REMEMBER)
    }

    fn locate(&self, peer: SocketAddrV4, asking: &str, server: Ipv4Addr) -> (SocketAddrV4, bool) {
        let here = SocketAddrV4::new(Ipv4Addr::LOCALHOST, peer.port());
        if *peer.ip() == server && self.knows(here, asking) {
            return (here, true);
        }
        (peer, self.knows(peer, asking))
    }
}

pub struct Relay {
    bind: IpAddr,
    realm: String,
    main_port: u16,
    second_port: u16,
    ports: [u16; 2],
    table: Mutex<Table>,
}

fn secret() -> String {
    hex::encode(&rand::random::<[u8; 12]>())
}

impl Relay {
    pub fn new(config: &Config) -> Self {
        Self {
            bind: config.server.bind,
            realm: config.client.domain.clone(),
            main_port: config.server.game_port,
            second_port: config.server.login_port,
            ports: config.friends.relay_ports,
            table: Mutex::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Table> {
        self.table.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn invite(&self, uid: i64, server: Ipv4Addr) -> [Value; 2] {
        let mut table = self.lock();
        let known = table.users.iter_mut().find(|(_, user)| user.uid == uid);
        let (name, password) = match known {
            Some((name, user)) => {
                user.server = server;
                (name.clone(), user.password.clone())
            }
            None => {
                let (name, password) = (secret(), secret());
                let user = User {
                    uid,
                    password: password.clone(),
                    server,
                    seen: HashMap::new(),
                };
                table.users.insert(name.clone(), user);
                (name, password)
            }
        };
        [self.main_port, self.second_port].map(|port| {
            json!({
                "turnEndpoint": {"address": server.octets(), "port": port},
                "username": name,
                "realm": self.realm,
                "password": password,
            })
        })
    }

    pub async fn serve(self: Arc<Self>, socket: UdpSocket, relaying: bool) {
        let socket = Arc::new(socket);
        let mut sweep = interval(SWEEP);
        let mut buf = [0; DATAGRAM];
        loop {
            let (size, from) = tokio::select! {
                got = socket.recv_from(&mut buf) => match got {
                    Ok((size, SocketAddr::V4(from))) => (size, from),
                    Ok(_) => continue,
                    Err(_) => {
                        sleep(PAUSE).await;
                        continue;
                    }
                },
                _ = sweep.tick() => {
                    self.expire();
                    continue;
                }
            };
            let datagram = &buf[..size];
            if let Some(request) = Request::parse(datagram) {
                if let Some(answer) = self.answer(&socket, from, &request, relaying) {
                    let _ = socket.send_to(&answer, from).await;
                }
            } else if relaying && let Some((out, to, size)) = self.outgoing(from, datagram) {
                let data = &datagram[CHANNEL_HEADER..CHANNEL_HEADER + size];
                let _ = out.send_to(data, to).await;
            }
        }
    }

    fn expire(&self) {
        let mut table = self.lock();
        let now = Instant::now();
        table.routes.retain(|_, route| route.until > now);
        for user in table.users.values_mut() {
            user.seen.retain(|_, at| at.elapsed() < REMEMBER);
        }
    }

    fn outgoing(
        &self,
        from: SocketAddrV4,
        datagram: &[u8],
    ) -> Option<(Arc<UdpSocket>, SocketAddrV4, usize)> {
        let head = datagram.get(..CHANNEL_HEADER)?;
        let channel = u16::from_be_bytes([head[0], head[1]]);
        let size = u16::from_be_bytes([head[2], head[3]]) as usize;
        if datagram.len() < CHANNEL_HEADER + size {
            return None;
        }
        let table = self.lock();
        let route = table.routes.get(&from)?;
        let mut peers = route.peers.iter().filter(|p| p.known);
        let peer = peers.find(|p| p.channel == Some(channel))?;
        Some((route.socket.clone(), peer.actual, size))
    }

    fn answer(
        self: &Arc<Self>,
        socket: &Arc<UdpSocket>,
        from: SocketAddrV4,
        request: &Request,
        relaying: bool,
    ) -> Option<Vec<u8>> {
        let name = request.user();
        let mut table = self.lock();
        let user = table.users.get_mut(name);
        if request.method == stun::BINDING {
            if let Some(user) = user {
                user.seen.insert(from, Instant::now());
            }
            let answer = request.accept();
            return Some(
                answer
                    .address(stun::XOR_MAPPED_ADDRESS, *from.ip(), from.port())
                    .address(stun::MAPPED_ADDRESS, *from.ip(), from.port())
                    .finish(),
            );
        }
        if !relaying {
            return None;
        }
        if name.is_empty() {
            let login = request
                .refuse(UNAUTHORIZED)
                .with(stun::REALM, self.realm.as_bytes())
                .with(stun::NONCE, secret().as_bytes());
            return Some(login.finish());
        }
        let Some(server) = user.map(|user| user.server) else {
            return Some(request.refuse(FORBIDDEN).finish());
        };
        Some(match request.method {
            stun::ALLOCATE => {
                let lifetime = request.lifetime().unwrap_or(LONGEST).clamp(1, LONGEST);
                let until = Instant::now() + Duration::from_secs(lifetime.into());
                let same = table.routes.get_mut(&from).filter(|r| r.owner == name);
                let port = match same {
                    Some(route) => {
                        route.until = until;
                        route.port
                    }
                    None => {
                        table.routes.retain(|_, route| route.owner != name);
                        let Some((relayed, port)) = self.open() else {
                            tracing::warn!("no free relay port");
                            return Some(request.refuse(FULL).finish());
                        };
                        let carry = self.clone().carry(socket.clone(), from, relayed.clone());
                        let route = Route {
                            owner: name.into(),
                            socket: relayed,
                            port,
                            until,
                            peers: Vec::new(),
                            carrier: tokio::spawn(carry).abort_handle(),
                        };
                        table.routes.insert(from, route);
                        tracing::info!(%from, port, "relay opened");
                        port
                    }
                };
                request
                    .accept()
                    .address(stun::XOR_RELAYED_ADDRESS, server, port)
                    .address(stun::XOR_MAPPED_ADDRESS, *from.ip(), from.port())
                    .with(stun::LIFETIME, &lifetime.to_be_bytes())
                    .finish()
            }
            stun::REFRESH => {
                let lifetime = request.lifetime().unwrap_or(LONGEST).min(LONGEST);
                let mine = table.routes.get_mut(&from).filter(|r| r.owner == name);
                if lifetime == 0 {
                    if mine.is_some() {
                        table.routes.remove(&from);
                    }
                } else if let Some(route) = mine {
                    route.until = Instant::now() + Duration::from_secs(lifetime.into());
                } else {
                    return Some(request.refuse(NO_ROUTE).finish());
                }
                request
                    .accept()
                    .with(stun::LIFETIME, &lifetime.to_be_bytes())
                    .finish()
            }
            stun::CREATE_PERMISSION | stun::CHANNEL_BIND => {
                let peers = request.peers();
                let peers: Vec<_> = peers
                    .into_iter()
                    .map(|p| table.locate(p, name, server))
                    .collect();
                let Some(&(first, known)) = peers.first() else {
                    return Some(request.refuse(BAD_REQUEST).finish());
                };
                let mine = table.routes.get_mut(&from).filter(|r| r.owner == name);
                let Some(route) = mine else {
                    return Some(request.refuse(NO_ROUTE).finish());
                };
                if request.method == stun::CREATE_PERMISSION {
                    for (peer, known) in peers {
                        route.permit(peer, known);
                    }
                } else {
                    let channel = request
                        .channel()
                        .filter(|c| (FIRST_CHANNEL..=LAST_CHANNEL).contains(c));
                    let taken = |p: &Peer| p.channel == channel && p.asked != first;
                    if channel.is_none() || route.peers.iter().any(taken) {
                        return Some(request.refuse(BAD_REQUEST).finish());
                    }
                    route.permit(first, known).channel = channel;
                }
                request.accept().finish()
            }
            _ => request.refuse(BAD_REQUEST).finish(),
        })
    }

    fn open(&self) -> Option<(Arc<UdpSocket>, u16)> {
        let [first, last] = self.ports;
        let bind = |port| -> io::Result<_> {
            let socket = std::net::UdpSocket::bind((self.bind, port))?;
            socket.set_nonblocking(true)?;
            let port = socket.local_addr()?.port();
            Ok((Arc::new(UdpSocket::from_std(socket)?), port))
        };
        (first..=last).find_map(|port| bind(port).ok())
    }

    async fn carry(
        self: Arc<Self>,
        main: Arc<UdpSocket>,
        client: SocketAddrV4,
        relayed: Arc<UdpSocket>,
    ) {
        let mut buf = [0; DATAGRAM];
        loop {
            let (size, from) = match relayed.recv_from(&mut buf[CHANNEL_HEADER..]).await {
                Ok((size, SocketAddr::V4(from))) => (size, from),
                Ok(_) => continue,
                Err(_) => {
                    sleep(PAUSE).await;
                    continue;
                }
            };
            let channel = {
                let mut table = self.lock();
                let route = table.routes.get_mut(&client);
                route.and_then(|r| r.channel_from(from))
            };
            if let Some(channel) = channel {
                buf[..2].copy_from_slice(&channel.to_be_bytes());
                buf[2..CHANNEL_HEADER].copy_from_slice(&(size as u16).to_be_bytes());
                let _ = main.send_to(&buf[..CHANNEL_HEADER + size], client).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::stun::tests::request;
    use tokio::time::timeout;

    const HERE: Ipv4Addr = Ipv4Addr::LOCALHOST;

    struct Phone {
        socket: UdpSocket,
        user: String,
        server: SocketAddr,
    }

    impl Phone {
        async fn receive(&self) -> Option<(Vec<u8>, SocketAddr)> {
            let mut buf = [0; DATAGRAM];
            let wait = timeout(Duration::from_millis(400), self.socket.recv_from(&mut buf));
            let (size, from) = wait.await.ok()?.ok()?;
            Some((buf[..size].to_vec(), from))
        }

        async fn ask(&self, method: u16, build: impl Fn(stun::Answer) -> stun::Answer) -> Vec<u8> {
            let packet = build(request(method).with(stun::USERNAME, self.user.as_bytes()));
            let sent = self.socket.send_to(&packet.finish(), self.server).await;
            sent.unwrap();
            self.receive()
                .await
                .map_or(Vec::new(), |(answer, _)| answer)
        }

        fn port(&self) -> u16 {
            self.socket.local_addr().unwrap().port()
        }
    }

    async fn phones() -> (Arc<Relay>, Phone, Phone) {
        let mut config = Config::sample();
        config.friends.relay_ports = [0, 0];
        let relay = Arc::new(Relay::new(&config));
        let main = UdpSocket::bind((HERE, 0)).await.unwrap();
        let server = main.local_addr().unwrap();
        tokio::spawn(relay.clone().serve(main, true));
        let phone = async |uid| Phone {
            socket: UdpSocket::bind((HERE, 0)).await.unwrap(),
            user: relay.invite(uid, HERE)[0]["username"]
                .as_str()
                .unwrap()
                .into(),
            server,
        };
        let (a, b) = (phone(1).await, phone(2).await);
        (relay.clone(), a, b)
    }

    fn relayed(answer: &[u8]) -> SocketAddr {
        assert_eq!(answer[..2], [0x01, 0x03]);
        let port = u16::from_be_bytes([answer[26], answer[27]]) ^ 0x2112;
        (HERE, port).into()
    }

    #[tokio::test]
    async fn two_players_talk_through_the_relay() {
        let (_relay, a, b) = phones().await;
        let mapped = b.ask(stun::BINDING, |p| p).await;
        assert_eq!(mapped[..2], [0x01, 0x01]);
        let there = relayed(&a.ask(stun::ALLOCATE, |p| p).await);
        let port = b.port();
        let bind = |p: stun::Answer| {
            p.with(stun::CHANNEL_NUMBER, &[0x40, 1, 0, 0]).address(
                stun::XOR_PEER_ADDRESS,
                HERE,
                port,
            )
        };
        assert_eq!(a.ask(stun::CHANNEL_BIND, bind).await[..2], [0x01, 0x09]);
        let packet = [&[0x40, 1, 0, 5], b"punch".as_slice()].concat();
        a.socket.send_to(&packet, a.server).await.unwrap();
        assert_eq!(b.receive().await.unwrap(), (b"punch".to_vec(), there));
        b.socket.send_to(b"kick!", there).await.unwrap();
        let back = [&[0x40, 1, 0, 5], b"kick!".as_slice()].concat();
        assert_eq!(a.receive().await.unwrap().0, back);

        let moved = UdpSocket::bind((HERE, 0)).await.unwrap();
        moved.send_to(b"moved", there).await.unwrap();
        assert_eq!(a.receive().await.unwrap().0[4..], *b"moved");

        let end = a
            .ask(stun::REFRESH, |p| p.with(stun::LIFETIME, &[0; 4]))
            .await;
        assert_eq!(end[end.len() - 4..], [0; 4]);
        b.socket.send_to(b"late", there).await.unwrap();
        assert!(a.receive().await.is_none());
    }

    #[tokio::test]
    async fn a_request_without_a_name_is_told_to_log_in() {
        let (relay, mut a, _b) = phones().await;
        let name = std::mem::take(&mut a.user);
        let login = a.ask(stun::ALLOCATE, |p| p).await;
        assert_eq!(login[..2], [0x01, 0x13]);
        assert_eq!(login[24..28], [0, 0, 4, 1]);
        let has = |text: &str| login.windows(text.len()).any(|w| w == text.as_bytes());
        assert!(has(&relay.realm));
        a.user = name;
        relayed(&a.ask(stun::ALLOCATE, |p| p).await);
    }

    #[tokio::test]
    async fn a_player_on_the_server_pc_is_found_behind_its_address() {
        let (relay, a, b) = phones().await;
        let outside = Ipv4Addr::new(192, 168, 1, 5);
        relay.invite(1, outside);
        b.ask(stun::BINDING, |p| p).await;
        a.ask(stun::ALLOCATE, |p| p).await;
        let port = b.port();
        let bind = |p: stun::Answer| {
            p.with(stun::CHANNEL_NUMBER, &[0x40, 1, 0, 0]).address(
                stun::XOR_PEER_ADDRESS,
                outside,
                port,
            )
        };
        a.ask(stun::CHANNEL_BIND, bind).await;
        let packet = [&[0x40, 1, 0, 5], b"punch".as_slice()].concat();
        a.socket.send_to(&packet, a.server).await.unwrap();
        assert_eq!(b.receive().await.unwrap().0, b"punch");
    }

    #[tokio::test]
    async fn strangers_are_refused_and_unknown_targets_get_nothing() {
        let (_relay, a, mut b) = phones().await;
        a.ask(stun::ALLOCATE, |p| p).await;
        let port = b.port();
        let bind = |p: stun::Answer| {
            p.with(stun::CHANNEL_NUMBER, &[0x40, 1, 0, 0]).address(
                stun::XOR_PEER_ADDRESS,
                HERE,
                port,
            )
        };
        let packet = [&[0x40, 1, 0, 5], b"punch".as_slice()].concat();
        let name = std::mem::replace(&mut b.user, "nobody".into());
        assert_eq!(b.ask(stun::BINDING, |p| p).await[..2], [0x01, 0x01]);
        assert_eq!(b.ask(stun::ALLOCATE, |p| p).await[..2], [0x01, 0x13]);
        assert_eq!(a.ask(stun::CHANNEL_BIND, bind).await[..2], [0x01, 0x09]);
        a.socket.send_to(&packet, a.server).await.unwrap();
        assert!(b.receive().await.is_none());

        b.user = name;
        b.ask(stun::BINDING, |p| p).await;
        a.ask(stun::CHANNEL_BIND, bind).await;
        a.socket.send_to(&packet, a.server).await.unwrap();
        assert_eq!(b.receive().await.unwrap().0, b"punch");
    }
}
