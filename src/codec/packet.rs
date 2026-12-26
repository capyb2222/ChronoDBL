use crate::codec::error::{CodecError, Result};
use crate::codec::reader::ByteStringReader;
use crate::codec::varint::{decode_vlong, encode_vlong};
use crate::codec::writer::ByteStringWriter;

pub const MAX_PACKET_SIZE: usize = 5000;

fn checksum(body: &[u8]) -> u16 {
    !body
        .iter()
        .fold(0i32, |s, &b| s.wrapping_add(b as i8 as i32)) as u16
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    pub body: Vec<u8>,
    pub encrypted: bool,
}

impl Packet {
    pub fn new(body: Vec<u8>) -> Self {
        Self {
            body,
            encrypted: false,
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut w = ByteStringWriter::with_capacity(self.body.len() + 5);
        let len = self.body.len() as i64;
        encode_vlong(&mut w, if self.encrypted { -len } else { len });
        w.write_bytes(&self.body)
            .write_short_le(checksum(&self.body) as i16);
        w.into_bytes()
    }

    #[cfg(test)]
    fn wrap(self) -> Self {
        Self {
            body: self.encode(),
            encrypted: true,
        }
    }

    pub fn unwrap_body(self) -> Result<Vec<u8>> {
        if !self.encrypted {
            return Ok(self.body);
        }
        match Self::decode(&self.body)? {
            Some((inner, used)) if used == self.body.len() => Ok(inner.body),
            _ => Err(CodecError::UnexpectedEof {
                need: self.body.len() + 1,
                have: self.body.len(),
            }),
        }
    }

    pub fn decode(buf: &[u8]) -> Result<Option<(Self, usize)>> {
        let mut r = ByteStringReader::new(buf);
        let len = match decode_vlong(&mut r) {
            Ok(v) => v,
            Err(CodecError::UnexpectedEof { .. }) => return Ok(None),
            Err(e) => return Err(e),
        };
        let size = len.unsigned_abs() as usize;
        if size > MAX_PACKET_SIZE {
            return Err(CodecError::FrameTooLarge {
                declared: size,
                max: MAX_PACKET_SIZE,
            });
        }
        if r.remaining() < size + 2 {
            return Ok(None);
        }
        let body = r.read_bytes(size)?.to_vec();
        let found = r.read_short_le()? as u16;
        let computed = checksum(&body);
        if found != computed {
            return Err(CodecError::ChecksumMismatch { found, computed });
        }
        Ok(Some((
            Self {
                body,
                encrypted: len < 0,
            },
            r.position(),
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_is_inverted_signed_sum() {
        assert_eq!(checksum(&[]), 0xffff);
        assert_eq!(checksum(&[1, 2, 3]), !6u16);
        assert_eq!(checksum(&[0xff]), 0);
    }

    #[test]
    fn roundtrip_and_partial() {
        let p = Packet::new((0..200u8).collect());
        let b = p.encode();
        assert_eq!(Packet::decode(&b[..b.len() - 1]).unwrap(), None);
        assert_eq!(Packet::decode(&b).unwrap(), Some((p, b.len())));
    }

    #[test]
    fn wrapped_packets_unwrap_to_the_inner_body() {
        let body: Vec<u8> = (0..50).collect();
        let b = Packet::new(body.clone()).wrap().encode();
        let (outer, used) = Packet::decode(&b).unwrap().unwrap();
        assert!(outer.encrypted);
        assert_eq!((outer.body.len(), used), (53, b.len()));
        assert_eq!(outer.body[0], 0xb2);
        assert_eq!(outer.unwrap_body().unwrap(), body);
    }

    #[test]
    fn corrupt_body_is_rejected() {
        let mut b = Packet::new(vec![9; 20]).encode();
        b[3] ^= 1;
        assert!(Packet::decode(&b).is_err());
    }
}
