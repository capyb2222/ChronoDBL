#[derive(Default)]
pub struct ByteStringWriter {
    buf: Vec<u8>,
}

impl ByteStringWriter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            buf: Vec::with_capacity(capacity),
        }
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.buf
    }

    pub fn write_byte(&mut self, v: u8) -> &mut Self {
        self.write_bytes(&[v])
    }

    pub fn write_bytes(&mut self, v: &[u8]) -> &mut Self {
        self.buf.extend_from_slice(v);
        self
    }

    pub fn write_short_le(&mut self, v: i16) -> &mut Self {
        self.write_bytes(&v.to_le_bytes())
    }

    pub fn write_int_le(&mut self, v: i32) -> &mut Self {
        self.write_bytes(&v.to_le_bytes())
    }

    pub fn write_long_le(&mut self, v: i64) -> &mut Self {
        self.write_bytes(&v.to_le_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::reader::ByteStringReader;

    #[test]
    fn roundtrip() {
        let mut w = ByteStringWriter::new();
        w.write_byte(0xab)
            .write_short_le(0x1122)
            .write_int_le(0x33445566)
            .write_long_le(-2);
        let bytes = w.into_bytes();
        let mut r = ByteStringReader::new(&bytes);
        assert_eq!(r.read_byte().unwrap(), 0xab);
        assert_eq!(r.read_short_le().unwrap(), 0x1122);
        assert_eq!(r.read_int_le().unwrap(), 0x33445566);
        assert_eq!(r.read_long_le().unwrap(), -2);
        assert_eq!(r.remaining(), 0);
    }
}
