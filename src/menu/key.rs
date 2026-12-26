use anyhow::{Result, bail};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, VK_F1,
};

#[derive(Debug, PartialEq)]
pub struct Key {
    pub name: String,
    pub code: u32,
    pub held: HOT_KEY_MODIFIERS,
}

fn code(name: &str) -> Option<u32> {
    let name = name.to_ascii_uppercase();
    match name.as_bytes() {
        [c] if c.is_ascii_alphanumeric() => Some(u32::from(*c)),
        [b'F', number @ ..] => {
            let number: u32 = std::str::from_utf8(number).ok()?.parse().ok()?;
            (1..=12)
                .contains(&number)
                .then(|| u32::from(VK_F1) + number - 1)
        }
        _ => None,
    }
}

impl Key {
    pub fn parse(text: &str) -> Result<Self> {
        let mut held = MOD_NOREPEAT;
        let mut parts: Vec<&str> = text.split('+').map(str::trim).collect();
        let last = parts.pop().and_then(code);
        for part in parts {
            held |= match part.to_ascii_lowercase().as_str() {
                "ctrl" => MOD_CONTROL,
                "alt" => MOD_ALT,
                "shift" => MOD_SHIFT,
                _ => bail!("{text} is not a key, use something like Ctrl+L"),
            };
        }
        match last {
            Some(code) => Ok(Self {
                name: text.into(),
                code,
                held,
            }),
            None => bail!("{text} is not a key, use something like Ctrl+L"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_read_from_plain_text() {
        let key = Key::parse("Ctrl+L").unwrap();
        assert_eq!((key.code, key.held), (76, MOD_NOREPEAT | MOD_CONTROL));
        let key = Key::parse("alt + shift + f5").unwrap();
        assert_eq!(key.code, u32::from(VK_F1) + 4);
        assert_eq!(key.held, MOD_NOREPEAT | MOD_ALT | MOD_SHIFT);
        assert!(Key::parse("Ctrl+").is_err() && Key::parse("Foo+L").is_err());
        assert!(Key::parse("F13").is_err());
    }
}
