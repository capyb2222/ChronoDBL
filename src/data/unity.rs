use anyhow::{Context, Result, bail};
use std::collections::HashMap;

const COMPRESSION: u32 = 0x3f;
const LISTING_AT_END: u32 = 0x80;
const PADDED_LISTING: u32 = 0x200;
const ALIGNED_SINCE: u32 = 7;
const HASH: usize = 16;

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let part = self.data.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(part)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    fn be16(&mut self) -> Option<u16> {
        self.array().map(u16::from_be_bytes)
    }

    fn be32(&mut self) -> Option<u32> {
        self.array().map(u32::from_be_bytes)
    }

    fn le32(&mut self) -> Option<i32> {
        self.array().map(i32::from_le_bytes)
    }

    fn word(&mut self) -> Option<&'a [u8]> {
        let size = self.data.get(self.at..)?.iter().position(|b| *b == 0)?;
        let word = self.take(size);
        self.at += 1;
        word
    }

    fn text(&mut self) -> Option<&'a str> {
        let size = self.le32()?.try_into().ok()?;
        let text = std::str::from_utf8(self.take(size)?).ok();
        self.align(4);
        text
    }

    fn align(&mut self, to: usize) {
        self.at = self.at.next_multiple_of(to);
    }
}

struct Block {
    size: usize,
    packed: usize,
    flags: u32,
}

fn inflate(packed: &[u8], size: usize, flags: u32) -> Result<Vec<u8>> {
    match flags & COMPRESSION {
        0 => Ok(packed.to_vec()),
        2 | 3 => Ok(lz4_flex::block::decompress(packed, size)?),
        other => bail!("unknown compression {other}"),
    }
}

fn blocks(listing: &[u8]) -> Option<Vec<Block>> {
    let mut r = Reader {
        data: listing,
        at: HASH,
    };
    let count = r.be32()?;
    (0..count)
        .map(|_| {
            Some(Block {
                size: r.be32()? as usize,
                packed: r.be32()? as usize,
                flags: r.be16()?.into(),
            })
        })
        .collect()
}

pub fn unpack(bundle: &[u8]) -> Result<Vec<u8>> {
    let cut = "the bundle is cut off";
    let mut r = Reader {
        data: bundle,
        at: 0,
    };
    if r.word() != Some(b"UnityFS") {
        bail!("not a Unity bundle");
    }
    let format = r.be32().context(cut)?;
    r.word().context(cut)?;
    r.word().context(cut)?;
    r.array::<8>().context(cut)?;
    let packed = r.be32().context(cut)? as usize;
    let size = r.be32().context(cut)? as usize;
    let flags = r.be32().context(cut)?;
    if format >= ALIGNED_SINCE {
        r.align(16);
    }
    let listing = if flags & LISTING_AT_END == 0 {
        r.take(packed)
    } else {
        bundle.len().checked_sub(packed).map(|at| &bundle[at..])
    };
    let listing = inflate(listing.context(cut)?, size, flags)?;
    if flags & PADDED_LISTING != 0 {
        r.align(16);
    }
    let mut out = Vec::new();
    for block in blocks(&listing).context(cut)? {
        let packed = r.take(block.packed).context(cut)?;
        out.extend(inflate(packed, block.size, block.flags)?);
    }
    Ok(out)
}

fn rows(data: &[u8], at: usize) -> Option<HashMap<i32, String>> {
    let mut r = Reader { data, at };
    r.text()?;
    let count = r.le32().filter(|n| *n > 0)?;
    (0..count)
        .map(|_| Some((r.le32()?, r.text()?.to_string())))
        .collect()
}

pub fn table(data: &[u8], name: &str) -> Option<HashMap<i32, String>> {
    let mut title = (name.len() as i32).to_le_bytes().to_vec();
    title.extend(name.as_bytes());
    title.resize(title.len().next_multiple_of(4), 0);
    let mut at = 0;
    loop {
        at += data
            .get(at..)?
            .windows(title.len())
            .position(|w| w == title)?;
        if at.is_multiple_of(4)
            && let Some(rows) = rows(data, at)
        {
            return Some(rows);
        }
        at += 1;
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn text(s: &str) -> Vec<u8> {
        let mut out = (s.len() as i32).to_le_bytes().to_vec();
        out.extend(s.as_bytes());
        out.resize(out.len().next_multiple_of(4), 0);
        out
    }

    pub fn asset(name: &str, rows: &[(i32, &str)]) -> Vec<u8> {
        let mut out = text(name);
        out.extend((rows.len() as i32).to_le_bytes());
        for (key, value) in rows {
            out.extend(key.to_le_bytes());
            out.extend(text(value));
        }
        out
    }

    pub fn bundle(data: &[u8]) -> Vec<u8> {
        let (first, second) = data.split_at(data.len() / 2);
        let small = lz4_flex::block::compress(second);
        let mut listing = vec![0; HASH];
        listing.extend(2u32.to_be_bytes());
        for (size, packed, flags) in [
            (first.len(), first.len(), 0u16),
            (second.len(), small.len(), 3),
        ] {
            listing.extend((size as u32).to_be_bytes());
            listing.extend((packed as u32).to_be_bytes());
            listing.extend(flags.to_be_bytes());
        }
        let packed = lz4_flex::block::compress(&listing);
        let mut out = b"UnityFS\0\0\0\0\x085.x.x\x006000.3.14f1\0".to_vec();
        out.extend([0; 8]);
        out.extend((packed.len() as u32).to_be_bytes());
        out.extend((listing.len() as u32).to_be_bytes());
        out.extend((PADDED_LISTING | 0x43).to_be_bytes());
        out.resize(out.len().next_multiple_of(16), 0);
        out.extend(packed);
        out.resize(out.len().next_multiple_of(16), 0);
        out.extend(first);
        out.extend(small);
        out
    }

    #[test]
    fn a_text_table_is_read_from_a_bundle() {
        let mut data = asset("OTHER", &[(1, "NAMES")]);
        data.extend(text("NAMES"));
        data.extend((-1i32).to_le_bytes());
        data.extend(asset("NAMES", &[(7, "Goku"), (9, "Rosé")]));
        let packed = bundle(&data);
        let open = unpack(&packed).unwrap();
        assert_eq!(open, data);
        let names = table(&open, "NAMES").unwrap();
        assert_eq!((names.len(), names[&9].as_str()), (2, "Rosé"));
        assert!(table(&open, "MISSING").is_none());
        for cut in [0, 9, 40, packed.len() - 1] {
            assert!(unpack(&packed[..cut]).is_err());
        }
    }
}
