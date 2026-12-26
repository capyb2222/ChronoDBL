pub fn encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn escape(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("\\x{b:02x}")).collect()
}

pub fn decode(text: &str) -> Option<Vec<u8>> {
    let pairs = text.as_bytes().chunks(2);
    pairs
        .map(|pair| {
            let pair = std::str::from_utf8(pair).ok().filter(|p| p.len() == 2)?;
            u8::from_str_radix(pair, 16).ok()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_reject_bad_text() {
        assert_eq!(decode(&encode(&[0, 0xc3, 0xff])), Some(vec![0, 0xc3, 0xff]));
        assert_eq!(escape(&[0, 0xc0]), "\\x00\\xc0");
        assert_eq!(decode("c3f"), None);
        assert_eq!(decode("zz"), None);
    }
}
