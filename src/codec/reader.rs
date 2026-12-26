use crate::codec::error::{CodecError, Result};

pub struct ByteStringReader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> ByteStringReader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    pub fn position(&self) -> usize {
        self.pos
    }

    pub fn remaining(&self) -> usize {
        self.bytes.len() - self.pos
    }

    pub fn read_bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        let rest = &self.bytes[self.pos..];
        let slice = rest.get(..n).ok_or(CodecError::UnexpectedEof {
            need: n,
            have: rest.len(),
        })?;
        self.pos += n;
        Ok(slice)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut out = [0; N];
        out.copy_from_slice(self.read_bytes(N)?);
        Ok(out)
    }

    pub fn read_byte(&mut self) -> Result<u8> {
        Ok(self.array::<1>()?[0])
    }

    pub fn read_short_le(&mut self) -> Result<i16> {
        self.array().map(i16::from_le_bytes)
    }

    pub fn read_int_le(&mut self) -> Result<i32> {
        self.array().map(i32::from_le_bytes)
    }

    pub fn read_long_le(&mut self) -> Result<i64> {
        self.array().map(i64::from_le_bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_advances() {
        let mut r = ByteStringReader::new(&[1, 2, 3, 4, 5]);
        assert_eq!(r.read_byte().unwrap(), 1);
        assert_eq!(r.read_short_le().unwrap(), 0x0302);
        assert_eq!((r.position(), r.remaining()), (3, 2));
    }

    #[test]
    fn a_short_read_is_an_error_and_does_not_advance() {
        let mut r = ByteStringReader::new(&[1]);
        assert!(r.read_int_le().is_err());
        assert!(r.read_bytes(usize::MAX).is_err());
        assert_eq!(r.read_byte().unwrap(), 1);
    }
}
