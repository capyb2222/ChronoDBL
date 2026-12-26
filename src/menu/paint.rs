use crate::emulator::Dial;
use std::ptr::null;
use windows_sys::Win32::Foundation::{COLORREF, HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateCompatibleBitmap,
    CreateCompatibleDC, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET, DEFAULT_PITCH,
    DRAW_TEXT_FORMAT, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_RIGHT, DT_SINGLELINE, DT_VCENTER,
    DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, GetStockObject, HDC, InvalidateRect,
    NULL_PEN, OUT_DEFAULT_PRECIS, PAINTSTRUCT, RoundRect, SRCCOPY, SelectObject, SetBkMode,
    SetTextColor, TRANSPARENT,
};

pub const WIDTH: i32 = 240;
pub const HEIGHT: i32 = 164;
const EDGE: i32 = 14;
const ROUND: i32 = 8;
const BOLD: i32 = 600;
const PLAIN: i32 = 400;

const BACK: COLORREF = rgb(22, 24, 30);
const RAISED: COLORREF = rgb(40, 44, 54);
const RAISED_HOVER: COLORREF = rgb(56, 61, 74);
const ORANGE: COLORREF = rgb(255, 173, 26);
const ORANGE_HOVER: COLORREF = rgb(255, 193, 77);
const RED: COLORREF = rgb(214, 64, 64);
const RED_HOVER: COLORREF = rgb(232, 90, 90);
const TEXT: COLORREF = rgb(240, 242, 246);
const FAINT: COLORREF = rgb(140, 146, 160);
const DARK: COLORREF = rgb(24, 20, 10);

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Part {
    Slower,
    Faster,
    Toggle,
}

const PARTS: [(Part, Area); 3] = [
    (Part::Slower, Area(EDGE, 42, 44, 40)),
    (Part::Faster, Area(WIDTH - EDGE - 44, 42, 44, 40)),
    (Part::Toggle, Area(EDGE, 94, WIDTH - 2 * EDGE, 38)),
];

#[derive(Clone, Copy)]
struct Area(i32, i32, i32, i32);

impl Area {
    fn scaled(self, dpi: u32) -> RECT {
        let Self(x, y, w, h) = self;
        RECT {
            left: scale(x, dpi),
            top: scale(y, dpi),
            right: scale(x + w, dpi),
            bottom: scale(y + h, dpi),
        }
    }
}

pub fn scale(n: i32, dpi: u32) -> i32 {
    n * dpi as i32 / 96
}

pub fn part_at(x: i32, y: i32, dpi: u32) -> Option<Part> {
    let inside = |r: RECT| (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y);
    let found = PARTS.iter().find(|(_, area)| inside(area.scaled(dpi)));
    found.map(|(part, _)| *part)
}

fn sentence(text: &str) -> String {
    let mut rest = text.chars();
    let first = rest.next().map(|c| c.to_ascii_uppercase());
    first.into_iter().chain(rest).collect()
}

struct Canvas {
    dc: HDC,
    dpi: u32,
}

impl Canvas {
    fn block(&self, area: Area, color: COLORREF) {
        let r = area.scaled(self.dpi);
        let round = scale(ROUND, self.dpi);
        unsafe {
            let brush = CreateSolidBrush(color);
            let old = SelectObject(self.dc, brush);
            let pen = SelectObject(self.dc, GetStockObject(NULL_PEN));
            RoundRect(self.dc, r.left, r.top, r.right, r.bottom, round, round);
            SelectObject(self.dc, pen);
            SelectObject(self.dc, old);
            DeleteObject(brush);
        }
    }

    fn text(&self, area: Area, text: &str, look: (i32, i32, COLORREF), side: DRAW_TEXT_FORMAT) {
        let (size, weight, color) = look;
        let face: Vec<u16> = "Segoe UI\0".encode_utf16().collect();
        let text: Vec<u16> = text.encode_utf16().collect();
        let mut r = area.scaled(self.dpi);
        unsafe {
            let font = CreateFontW(
                -scale(size, self.dpi),
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET.into(),
                OUT_DEFAULT_PRECIS.into(),
                CLIP_DEFAULT_PRECIS.into(),
                CLEARTYPE_QUALITY.into(),
                DEFAULT_PITCH.into(),
                face.as_ptr(),
            );
            let old = SelectObject(self.dc, font);
            SetBkMode(self.dc, TRANSPARENT as i32);
            SetTextColor(self.dc, color);
            let how = side | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS;
            DrawTextW(self.dc, text.as_ptr(), text.len() as i32, &mut r, how);
            SelectObject(self.dc, old);
            DeleteObject(font);
        }
    }

    fn menu(&self, dial: &Dial, key: &str, hover: Option<Part>) {
        let line = |y, h| Area(EDGE, y, WIDTH - 2 * EDGE, h);
        self.text(line(10, 22), "Game speed", (14, BOLD, TEXT), DT_LEFT);
        self.text(line(10, 22), key, (12, PLAIN, FAINT), DT_RIGHT);
        let speed = format!("{}x", dial.speed);
        let color = if dial.active { ORANGE } else { TEXT };
        self.text(line(42, 40), &speed, (26, BOLD, color), DT_CENTER);
        for (part, area) in PARTS {
            let hover = hover == Some(part);
            let (label, back, front) = match (part, dial.active) {
                (Part::Slower, _) => ("\u{2212}", None, TEXT),
                (Part::Faster, _) => ("+", None, TEXT),
                (Part::Toggle, false) => ("Activate", Some((ORANGE, ORANGE_HOVER)), DARK),
                (Part::Toggle, true) => ("Deactivate", Some((RED, RED_HOVER)), TEXT),
            };
            let (plain, lit) = back
                .filter(|_| !dial.busy)
                .unwrap_or((RAISED, RAISED_HOVER));
            self.block(area, if hover { lit } else { plain });
            let front = if dial.busy { FAINT } else { front };
            self.text(area, label, (15, BOLD, front), DT_CENTER);
        }
        let note = match (&dial.problem, dial.active) {
            (Some(problem), _) => (sentence(problem), RED_HOVER),
            (None, true) => ("The whole game is faster now".into(), FAINT),
            (None, false) => ("Normal speed".into(), FAINT),
        };
        self.text(line(137, 20), &note.0, (12, PLAIN, note.1), DT_CENTER);
    }
}

pub fn draw(window: HWND, dpi: u32, dial: &Dial, key: &str, hover: Option<Part>) {
    let all = Area(0, 0, WIDTH, HEIGHT).scaled(dpi);
    unsafe {
        let mut paint: PAINTSTRUCT = std::mem::zeroed();
        let screen = BeginPaint(window, &mut paint);
        let dc = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, all.right, all.bottom);
        let old = SelectObject(dc, bitmap);
        let brush = CreateSolidBrush(BACK);
        FillRect(dc, &all, brush);
        DeleteObject(brush);
        Canvas { dc, dpi }.menu(dial, key, hover);
        BitBlt(screen, 0, 0, all.right, all.bottom, dc, 0, 0, SRCCOPY);
        SelectObject(dc, old);
        DeleteObject(bitmap);
        DeleteDC(dc);
        EndPaint(window, &paint);
    }
}

pub fn refresh(window: HWND) {
    unsafe {
        InvalidateRect(window, null(), 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicks_find_the_buttons_at_any_scale() {
        assert_eq!(part_at(20, 50, 96), Some(Part::Slower));
        assert_eq!(part_at(220, 50, 96), Some(Part::Faster));
        assert_eq!(part_at(120, 110, 96), Some(Part::Toggle));
        assert_eq!(part_at(120, 15, 96), None);
        assert_eq!(part_at(240, 220, 192), Some(Part::Toggle));
    }
}
