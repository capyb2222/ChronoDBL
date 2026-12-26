use crate::app::App;
use crate::emulator::{Dial, Emulator};
use crate::menu::key::Key;
use crate::menu::paint::{self, HEIGHT, Part, WIDTH, draw, part_at, scale};
use anyhow::{Context, Result, bail};
use std::io::Error;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::Arc;
use tokio::runtime::Handle;
use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetThreadDpiAwarenessContext,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, ReleaseCapture, SetCapture, UnregisterHotKey,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetCursorPos, GetForegroundWindow,
    GetMessageW, GetWindowRect, GetWindowThreadProcessId, HWND_TOPMOST, IDC_ARROW, IsIconic,
    LoadCursorW, MSG, RegisterClassW, SW_HIDE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetTimer,
    SetWindowPos, ShowWindow, WM_HOTKEY, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT,
    WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const HOTKEY: i32 = 1;
const TIMER: usize = 1;
const TICK_MS: u32 = 100;
const DROP: i32 = 70;

struct Menu<'a> {
    app: &'a Arc<App>,
    emulator: &'a Emulator,
    key: &'a Key,
    runtime: &'a Handle,
    window: HWND,
    front: HWND,
    game: Option<HWND>,
    listening: bool,
    open: bool,
    place: Option<POINT>,
    grip: Option<POINT>,
    shown: Option<RECT>,
    drawn: Option<(Dial, Option<Part>)>,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn program(window: HWND) -> Option<String> {
    let mut path = [0u16; 1024];
    let mut len = path.len() as u32;
    let found = unsafe {
        let mut id = 0;
        GetWindowThreadProcessId(window, &mut id);
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
        if process.is_null() {
            return None;
        }
        let found = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut len);
        CloseHandle(process);
        found
    };
    let path = String::from_utf16_lossy(&path[..len as usize]);
    let name = Path::new(&path).file_stem()?.to_str()?.to_owned();
    (found != 0).then_some(name)
}

fn bounds(window: HWND) -> RECT {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(window, &mut rect) };
    rect
}

fn point(lparam: LPARAM) -> POINT {
    POINT {
        x: i32::from(lparam as i16),
        y: i32::from((lparam >> 16) as i16),
    }
}

fn cursor() -> POINT {
    let mut at = POINT::default();
    unsafe { GetCursorPos(&mut at) };
    at
}

impl Menu<'_> {
    fn dpi(&self) -> u32 {
        let dpi = unsafe { GetDpiForWindow(self.game.unwrap_or(self.window)) };
        if dpi == 0 { 96 } else { dpi }
    }

    fn watch_front(&mut self) {
        let front = unsafe { GetForegroundWindow() };
        if front != self.front {
            self.front = front;
            let wanted = &self.app.config.emulator.speed.window;
            let is_game = program(front).is_some_and(|name| name.eq_ignore_ascii_case(wanted));
            self.game = is_game.then_some(front);
        }
        let listen = self.game.is_some();
        if listen && !self.listening {
            let (held, code) = (self.key.held, self.key.code);
            self.listening = unsafe { RegisterHotKey(self.window, HOTKEY, held, code) } != 0;
        } else if !listen && self.listening {
            unsafe { UnregisterHotKey(self.window, HOTKEY) };
            self.listening = false;
        }
    }

    fn arrange(&mut self) {
        let game = self
            .game
            .filter(|g| self.open && unsafe { IsIconic(*g) } == 0);
        let Some(game) = game else {
            if self.shown.take().is_some() {
                unsafe { ShowWindow(self.window, SW_HIDE) };
            }
            return;
        };
        let (dpi, area) = (self.dpi(), bounds(game));
        let (width, height) = (scale(WIDTH, dpi), scale(HEIGHT, dpi));
        let place = *self.place.get_or_insert(POINT {
            x: (area.right - area.left - width) / 2,
            y: scale(DROP, dpi),
        });
        let (left, top) = (area.left + place.x, area.top + place.y);
        let want = RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        };
        let same = |r: &RECT| {
            (r.left, r.top, r.right, r.bottom) == (want.left, want.top, want.right, want.bottom)
        };
        if !self.shown.as_ref().is_some_and(same) {
            let how = SWP_NOACTIVATE | SWP_SHOWWINDOW;
            unsafe { SetWindowPos(self.window, HWND_TOPMOST, left, top, width, height, how) };
            self.shown = Some(want);
            self.drawn = None;
        }
    }

    fn hover(&self) -> Option<Part> {
        let mut at = cursor();
        unsafe { ScreenToClient(self.window, &mut at) };
        part_at(at.x, at.y, self.dpi())
    }

    fn tick(&mut self) {
        self.watch_front();
        self.arrange();
        if self.shown.is_some() {
            let now = Some((self.emulator.dial().clone(), self.hover()));
            if now != self.drawn {
                self.drawn = now;
                paint::refresh(self.window);
            }
        }
    }

    fn set(&self, speed: u32, active: bool) {
        let app = self.app.clone();
        self.emulator.dial().busy = true;
        self.runtime.spawn(async move {
            if let Some(emulator) = &app.emulator
                && let Err(e) = emulator.set_speed(speed, active).await
            {
                tracing::warn!("speed: {e:#}");
            }
        });
    }

    fn step(&self, faster: bool) {
        let choices = &self.app.config.emulator.speed.choices;
        let (now, active) = {
            let dial = self.emulator.dial();
            (dial.speed, dial.active)
        };
        let next = if faster {
            choices.iter().filter(|c| **c > now).min()
        } else {
            choices.iter().filter(|c| **c < now).max()
        };
        match next {
            Some(speed) if active => self.set(*speed, true),
            Some(speed) => self.emulator.dial().speed = *speed,
            None => {}
        }
    }

    fn press(&mut self, at: POINT) {
        let dial = self.emulator.dial().clone();
        match part_at(at.x, at.y, self.dpi()) {
            Some(_) if dial.busy => {}
            Some(Part::Toggle) => self.set(dial.speed, !dial.active),
            Some(part) => self.step(part == Part::Faster),
            None => {
                self.grip = Some(at);
                unsafe { SetCapture(self.window) };
            }
        }
        self.tick();
    }

    fn drag(&mut self) {
        if let (Some(grip), Some(game)) = (self.grip, self.game) {
            let (at, area) = (cursor(), bounds(game));
            self.place = Some(POINT {
                x: at.x - grip.x - area.left,
                y: at.y - grip.y - area.top,
            });
        }
        self.tick();
    }

    fn handle(&mut self, message: &MSG) -> bool {
        match message.message {
            WM_HOTKEY => {
                self.open = !self.open;
                self.tick();
            }
            WM_TIMER => self.tick(),
            WM_LBUTTONDOWN => self.press(point(message.lParam)),
            WM_MOUSEMOVE => self.drag(),
            WM_LBUTTONUP => {
                self.grip = None;
                unsafe { ReleaseCapture() };
            }
            WM_PAINT => {
                let dial = self.emulator.dial().clone();
                draw(self.window, self.dpi(), &dial, &self.key.name, self.hover());
            }
            _ => return false,
        }
        true
    }
}

fn create() -> Result<HWND> {
    let (class, title) = (wide("LegendsSpeed"), wide("ChronoDBL speed"));
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(null());
        let kind = WNDCLASSW {
            lpfnWndProc: Some(DefWindowProcW),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        if RegisterClassW(&kind) == 0 {
            bail!(Error::last_os_error());
        }
        let window = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            0,
            0,
            WIDTH,
            HEIGHT,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if window.is_null() {
            bail!(Error::last_os_error());
        }
        let corner = DWMWCP_ROUND;
        DwmSetWindowAttribute(
            window,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&raw const corner).cast(),
            size_of_val(&corner) as u32,
        );
        if SetTimer(window, TIMER, TICK_MS, None) == 0 {
            bail!(Error::last_os_error());
        }
        Ok(window)
    }
}

pub fn run(app: &Arc<App>, key: &Key, runtime: &Handle) -> Result<()> {
    let window = create().context("creating the window")?;
    let mut menu = Menu {
        app,
        emulator: app.emulator.as_ref().context("no emulator")?,
        key,
        runtime,
        window,
        front: null_mut(),
        game: None,
        listening: false,
        open: false,
        place: None,
        grip: None,
        shown: None,
        drawn: None,
    };
    let mut message = MSG::default();
    while unsafe { GetMessageW(&mut message, null_mut(), 0, 0) } > 0 {
        if !menu.handle(&message) {
            unsafe { DispatchMessageW(&message) };
        }
    }
    Ok(())
}
