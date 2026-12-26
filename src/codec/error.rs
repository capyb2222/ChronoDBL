use thiserror::Error;

pub type Result<T> = std::result::Result<T, CodecError>;

#[derive(Debug, Error)]
pub enum CodecError {
    #[error("unexpected end of input: needed {need} bytes, had {have}")]
    UnexpectedEof { need: usize, have: usize },

    #[error("varint did not terminate within 64 bits")]
    VarintTooLong,

    #[error("declared frame length {declared} exceeds the maximum of {max}")]
    FrameTooLarge { declared: usize, max: usize },

    #[error("checksum mismatch: frame carried {found:#06x}, computed {computed:#06x}")]
    ChecksumMismatch { found: u16, computed: u16 },
}
