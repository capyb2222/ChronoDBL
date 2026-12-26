use std::net::{Ipv4Addr, SocketAddrV4};

pub const BINDING: u16 = 1;
pub const ALLOCATE: u16 = 3;
pub const REFRESH: u16 = 4;
pub const CREATE_PERMISSION: u16 = 8;
pub const CHANNEL_BIND: u16 = 9;

pub const MAPPED_ADDRESS: u16 = 0x01;
pub const USERNAME: u16 = 0x06;
pub const ERROR_CODE: u16 = 0x09;
pub const CHANNEL_NUMBER: u16 = 0x0C;
pub const LIFETIME: u16 = 0x0D;
pub const XOR_PEER_ADDRESS: u16 = 0x12;
pub const REALM: u16 = 0x14;
pub const NONCE: u16 = 0x15;
pub const XOR_RELAYED_ADDRESS: u16 = 0x16;
pub const XOR_MAPPED_ADDRESS: u16 = 0x20;

const SUCCESS: u16 = 0x0100;
const FAILURE: u16 = 0x0110;
const HEADER: usize = 20;
const IPV4: u8 = 1;

pub struct Request<'a> {
    pub method: u16,
    id: [u8; 16],
    attributes: Vec<(u16, &'a [u8])>,
}

fn word(b: &[u8]) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(..2)?.try_into().ok()?))
}

fn mask(id: &[u8; 16], port: u16, ip: [u8; 4]) -> (u16, [u8; 4]) {
    let port = port ^ u16::from_be_bytes([id[0], id[1]]);
    (port, std::array::from_fn(|i| ip[i] ^ id[i]))
}

impl<'a> Request<'a> {
    pub fn parse(datagram: &'a [u8]) -> Option<Self> {
        if datagram.len() < HEADER || datagram[0] >= 0x40 {
            return None;
        }
        let end = datagram.len().min(HEADER + word(&datagram[2..])? as usize);
        let mut rest = &datagram[HEADER..end];
        let mut attributes = Vec::new();
        while let (Some(kind), Some(size)) = (word(rest), rest.get(2..).and_then(word)) {
            let size = size as usize;
            let Some(value) = rest.get(4..4 + size) else {
                break;
            };
            attributes.push((kind, value));
            rest = rest.get(4 + size.next_multiple_of(4)..).unwrap_or_default();
        }
        Some(Self {
            method: word(datagram)?,
            id: datagram[4..HEADER].try_into().ok()?,
            attributes,
        })
    }

    fn all(&self, kind: u16) -> impl Iterator<Item = &'a [u8]> {
        let found = self.attributes.iter().filter(move |(k, _)| *k == kind);
        found.map(|(_, value)| *value)
    }

    pub fn user(&self) -> &'a str {
        let name = self.all(USERNAME).next().unwrap_or_default();
        std::str::from_utf8(name)
            .unwrap_or_default()
            .trim_end_matches('\0')
    }

    pub fn lifetime(&self) -> Option<u32> {
        let value = self.all(LIFETIME).next()?;
        Some(u32::from_be_bytes(value.try_into().ok()?))
    }

    pub fn channel(&self) -> Option<u16> {
        word(self.all(CHANNEL_NUMBER).next()?)
    }

    pub fn peers(&self) -> Vec<SocketAddrV4> {
        let read = |value: &[u8]| {
            let ip = value.get(4..8)?.try_into().ok()?;
            let (port, ip) = mask(&self.id, word(value.get(2..)?)?, ip);
            (value[1] == IPV4).then(|| SocketAddrV4::new(ip.into(), port))
        };
        self.all(XOR_PEER_ADDRESS).filter_map(read).collect()
    }

    pub fn accept(&self) -> Answer {
        Answer::new(self, SUCCESS)
    }

    pub fn refuse(&self, code: u16) -> Answer {
        let value = [0, 0, (code / 100) as u8, (code % 100) as u8];
        Answer::new(self, FAILURE).with(ERROR_CODE, &value)
    }
}

pub struct Answer {
    id: [u8; 16],
    bytes: Vec<u8>,
}

impl Answer {
    fn new(request: &Request, class: u16) -> Self {
        let mut bytes = (request.method | class).to_be_bytes().to_vec();
        bytes.extend([0, 0]);
        bytes.extend(request.id);
        Self {
            id: request.id,
            bytes,
        }
    }

    pub fn with(mut self, kind: u16, value: &[u8]) -> Self {
        self.bytes.extend(kind.to_be_bytes());
        self.bytes.extend((value.len() as u16).to_be_bytes());
        self.bytes.extend(value);
        self.bytes.resize(self.bytes.len().next_multiple_of(4), 0);
        self
    }

    pub fn address(self, kind: u16, ip: Ipv4Addr, port: u16) -> Self {
        let (port, ip) = match kind {
            MAPPED_ADDRESS => (port, ip.octets()),
            _ => mask(&self.id, port, ip.octets()),
        };
        let mut value = vec![0, IPV4];
        value.extend(port.to_be_bytes());
        value.extend(ip);
        self.with(kind, &value)
    }

    pub fn finish(mut self) -> Vec<u8> {
        let size = (self.bytes.len() - HEADER) as u16;
        self.bytes[2..4].copy_from_slice(&size.to_be_bytes());
        self.bytes
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const ID: [u8; 16] = [
        0x21, 0x12, 0xA4, 0x42, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12,
    ];

    pub fn request(method: u16) -> Answer {
        let empty = Request {
            method,
            id: ID,
            attributes: Vec::new(),
        };
        Answer::new(&empty, 0)
    }

    #[test]
    fn requests_are_read_and_addresses_are_masked() {
        let ip = Ipv4Addr::new(192, 0, 2, 1);
        let packet = request(CHANNEL_BIND)
            .with(USERNAME, b"abcde")
            .with(CHANNEL_NUMBER, &[0x40, 0, 0, 0])
            .address(XOR_PEER_ADDRESS, ip, 32853)
            .finish();
        let r = Request::parse(&packet).unwrap();
        assert_eq!(
            (r.method, r.user(), r.channel()),
            (9, "abcde", Some(0x4000))
        );
        assert_eq!(r.peers(), [SocketAddrV4::new(ip, 32853)]);
        assert_eq!(
            packet[packet.len() - 6..],
            [0xA1, 0x47, 0xE1, 0x12, 0xA6, 0x43]
        );
        assert_eq!(r.lifetime(), None);
        assert_eq!(r.refuse(403).finish()[..2], [0x01, 0x19]);
    }

    #[test]
    fn broken_packets_never_panic() {
        let packet = request(ALLOCATE).with(USERNAME, b"abcde").finish();
        for n in 0..packet.len() {
            Request::parse(&packet[..n]);
        }
        for i in 0..packet.len() {
            let mut bad = packet.clone();
            bad[i] = 0xFF;
            if let Some(r) = Request::parse(&bad) {
                r.peers();
                r.user();
            }
        }
        assert!(Request::parse(&[0x40; 40]).is_none());
    }
}
