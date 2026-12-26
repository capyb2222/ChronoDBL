use crate::codec::error::{CodecError, Result};
use crate::codec::reader::ByteStringReader;
use crate::codec::writer::ByteStringWriter;

const MAX_LEN: usize = 10;
const LAST: u8 = 0x80;
const SIGN: u8 = 0x40;

pub fn encode_vlong(w: &mut ByteStringWriter, value: i64) {
    let sign = if value < 0 { SIGN } else { 0 };
    let mut u = (value ^ (value >> 63)) as u64;
    let mut byte = (u & 0x3f) as u8 | sign;
    u >>= 6;
    while u != 0 {
        w.write_byte(byte);
        byte = (u & 0x7f) as u8;
        u >>= 7;
    }
    w.write_byte(byte | LAST);
}

pub fn decode_vlong(r: &mut ByteStringReader) -> Result<i64> {
    let first = r.read_byte()?;
    let mut value = (first & 0x3f) as u64;
    let mut shift = 6u32;
    let mut last = first;
    let mut read = 1;
    while last & LAST == 0 {
        if read == MAX_LEN {
            return Err(CodecError::VarintTooLong);
        }
        last = r.read_byte()?;
        value |= ((last & 0x7f) as u64) << shift;
        shift += 7;
        read += 1;
    }
    let mask = if first & SIGN != 0 { -1i64 } else { 0 };
    Ok(value as i64 ^ mask)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enc(v: i64) -> Vec<u8> {
        let mut w = ByteStringWriter::new();
        encode_vlong(&mut w, v);
        w.into_bytes()
    }

    #[test]
    fn known_encodings() {
        assert_eq!(enc(0), [0x80]);
        assert_eq!(enc(1), [0x81]);
        assert_eq!(enc(63), [0xbf]);
        assert_eq!(enc(64), [0x00, 0x81]);
        assert_eq!(enc(-1), [0xc0]);
        assert_eq!(enc(-65), [0x40, 0x81]);
    }

    #[test]
    fn roundtrips() {
        for v in [
            0,
            1,
            -1,
            63,
            64,
            -64,
            -65,
            5000,
            8191,
            8192,
            1 << 40,
            i64::MAX,
            i64::MIN,
        ] {
            let b = enc(v);
            let mut r = ByteStringReader::new(&b);
            assert_eq!(decode_vlong(&mut r).unwrap(), v);
            assert_eq!(r.remaining(), 0);
        }
    }

    #[test]
    fn truncated_is_an_error() {
        assert!(decode_vlong(&mut ByteStringReader::new(&[0x00, 0x01])).is_err());
    }
}
