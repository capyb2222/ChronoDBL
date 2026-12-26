use anstyle::{AnsiColor, Style};
use std::fmt::Display;

pub const TITLE: Style = AnsiColor::BrightYellow.on_default().bold();
pub const NAME: Style = AnsiColor::BrightCyan.on_default();
pub const GOOD: Style = AnsiColor::BrightGreen.on_default();
pub const BAD: Style = AnsiColor::BrightRed.on_default();
pub const FAINT: Style = AnsiColor::BrightBlack.on_default();

const RANKS: [(&str, Style); 6] = [
    ("HERO", FAINT),
    ("EXTREME", AnsiColor::BrightBlue.on_default()),
    ("SPARKING", AnsiColor::BrightYellow.on_default()),
    ("LEGENDS LIMITED", AnsiColor::BrightRed.on_default()),
    ("ULTRA", AnsiColor::BrightMagenta.on_default()),
    ("LEGEND", AnsiColor::BrightMagenta.on_default().bold()),
];

pub fn paint(style: Style, text: impl Display) -> String {
    format!("{style}{text}{style:#}")
}

pub fn rank(name: &str) -> Style {
    RANKS
        .iter()
        .find(|(n, _)| *n == name)
        .map_or(Style::new(), |(_, s)| *s)
}

pub type Cell = (Style, String);

pub fn table(rows: &[Vec<Cell>]) -> Vec<String> {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let wide = |c: usize| {
        rows.iter()
            .filter_map(|r| r.get(c))
            .map(|(_, t)| t.chars().count())
            .max()
            .unwrap_or(0)
    };
    let widths: Vec<usize> = (0..columns).map(wide).collect();
    let line = |row: &Vec<Cell>| {
        let mut out = String::new();
        for (i, (style, text)) in row.iter().enumerate() {
            out += &paint(*style, text);
            if i + 1 < row.len() {
                out += &" ".repeat(widths[i] - text.chars().count() + 2);
            }
        }
        out
    };
    rows.iter().map(line).collect()
}

pub fn number(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::from(if n < 0 { "-" } else { "" });
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(d);
    }
    out
}

pub fn plural(n: usize, one: &str) -> String {
    format!(
        "{} {one}{}",
        number(n as i64),
        if n == 1 { "" } else { "s" }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_get_separators() {
        assert_eq!(number(0), "0");
        assert_eq!(number(-1_234), "-1,234");
        assert_eq!(number(215_000_000), "215,000,000");
        assert_eq!(plural(1, "equip"), "1 equip");
    }

    #[test]
    fn columns_line_up() {
        let plain = |t: &str| (Style::new(), t.to_string());
        let rows = [
            vec![plain("a"), plain("x")],
            vec![plain("Ros\u{e9}"), plain("y")],
        ];
        let text = table(&rows).join("\n");
        assert_eq!(
            anstream::adapter::strip_str(&text).to_string(),
            "a     x\nRos\u{e9}  y"
        );
    }
}
