//! Tray icon, its menu, and the "press a key" window.

use crate::hotkey::Hotkey;
use std::cell::{Cell, RefCell};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, COLOR_WINDOW, DEFAULT_GUI_FONT, DT_CENTER, DT_NOPREFIX, DT_WORDBREAK, DrawTextW,
    EndPaint, GetStockObject, GetSysColorBrush, InvalidateRect, PAINTSTRUCT, SelectObject,
    SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN, VK_CONTROL,
    VK_ESCAPE, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result, w};

/// Sent to the main window for clicks on the tray icon.
pub const WM_TRAY: u32 = WM_APP + 1;
/// Sent to the main window when a new key is picked. `wparam` is a packed `Hotkey`.
pub const WM_HOTKEY_PICKED: u32 = WM_APP + 2;
/// Sent to the main window when checking for or downloading an update has ended.
pub const WM_UPDATE: u32 = WM_APP + 3;

pub const CMD_TOGGLE: i32 = 1;
pub const CMD_HOTKEY: i32 = 2;
pub const CMD_STARTUP: i32 = 3;
pub const CMD_QUIT: i32 = 4;
pub const CMD_UPDATE: i32 = 5;
pub const CMD_AUTO_UPDATE: i32 = 6;

pub struct Menu<'a> {
    pub muted: bool,
    pub hotkey: &'a str,
    pub startup: bool,
    /// Text of the update item, and whether it can be clicked.
    pub update: (&'a str, bool),
    pub auto_update: bool,
}

pub struct Tray {
    hwnd: HWND,
    normal: HICON,
    muted: HICON,
}

impl Tray {
    pub fn new(hwnd: HWND) -> Result<Self> {
        let size = unsafe { GetSystemMetrics(SM_CXSMICON) };
        Ok(Self { hwnd, normal: draw_icon(size, false)?, muted: draw_icon(size, true)? })
    }

    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            ..Default::default()
        }
    }

    /// Shows the icon, adding it first if it isn't there yet.
    pub fn show(&self, muted: bool, tip: &str) {
        let mut data = self.data();
        data.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE;
        data.uCallbackMessage = WM_TRAY;
        data.hIcon = if muted { self.muted } else { self.normal };
        copy_text(&mut data.szTip, tip);
        unsafe {
            if !Shell_NotifyIconW(NIM_MODIFY, &data).as_bool() {
                let _ = Shell_NotifyIconW(NIM_ADD, &data);
            }
        }
    }

    pub fn notify(&self, text: &str) {
        let mut data = self.data();
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = NIIF_INFO;
        copy_text(&mut data.szInfoTitle, "Hush");
        copy_text(&mut data.szInfo, text);
        let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
    }

    pub fn remove(&self) {
        let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &self.data()) };
    }
}

/// Copies text into a fixed buffer, always leaving a terminating zero.
fn copy_text(buffer: &mut [u16], text: &str) {
    let room = buffer.len() - 1;
    for (slot, c) in buffer[..room].iter_mut().zip(text.encode_utf16()) {
        *slot = c;
    }
}

/// Shows the menu at the cursor and returns the chosen `CMD_*`, or 0.
pub fn show_menu(hwnd: HWND, items: &Menu) -> Result<i32> {
    let toggle = if items.muted { "Unmute Valorant" } else { "Mute Valorant" };
    let hotkey = items.hotkey;
    let checked = |on| if on { MF_CHECKED } else { MF_UNCHECKED };
    let (update, clickable) = items.update;
    let enabled = if clickable { MF_ENABLED } else { MF_GRAYED };
    unsafe {
        let menu = CreatePopupMenu()?;
        let add = |flags, id: i32, text: &str| {
            AppendMenuW(menu, MF_STRING | flags, id as usize, &HSTRING::from(text))
        };
        let filled = add(MF_ENABLED, CMD_TOGGLE, &format!("{toggle}\t{hotkey}"))
            .and_then(|_| add(MF_ENABLED, CMD_HOTKEY, "Change hotkey..."))
            .and_then(|_| add(checked(items.startup), CMD_STARTUP, "Start with Windows"))
            .and_then(|_| AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()))
            .and_then(|_| add(enabled, CMD_UPDATE, update))
            .and_then(|_| add(checked(items.auto_update), CMD_AUTO_UPDATE, "Check automatically"))
            .and_then(|_| AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()))
            .and_then(|_| add(MF_ENABLED, CMD_QUIT, "Quit"));
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        // Without this the menu stays open when you click elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
        let choice = TrackPopupMenu(menu, flags, at.x, at.y, None, hwnd, None);
        let _ = DestroyMenu(menu);
        filled.map(|_| choice.0)
    }
}

/// Draws a white speaker on a green tile, or a crossed-out one on red.
fn draw_icon(size: i32, muted: bool) -> Result<HICON> {
    const SAMPLES: i32 = 4;
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (mut tile, mut white) = (0, 0);
            for s in 0..SAMPLES * SAMPLES {
                let at =
                    |p: i32, s: i32| (p as f32 + (s as f32 + 0.5) / SAMPLES as f32) / size as f32;
                let (u, v) = (at(x, s % SAMPLES), at(y, s / SAMPLES));
                if in_tile(u, v) {
                    tile += 1;
                    white += i32::from(in_speaker(u, v, muted));
                }
            }
            let [r, g, b] = if muted { [210, 50, 50] } else { [30, 140, 90] };
            let mix = |c: i32| ((c * (tile - white) + 255 * white) / tile.max(1)) as u8;
            let alpha = (tile * 255 / (SAMPLES * SAMPLES)) as u8;
            pixels.extend([mix(b), mix(g), mix(r), alpha]);
        }
    }
    // The mask is unused for 32-bit icons but must be valid; its rows are 16-bit aligned.
    let mask = vec![0u8; ((size + 15) / 16 * 2 * size) as usize];
    unsafe { CreateIcon(None, size, size, 1, 32, mask.as_ptr(), pixels.as_ptr()) }
}

fn in_tile(u: f32, v: f32) -> bool {
    const R: f32 = 0.2;
    let dx = (u - u.clamp(R, 1.0 - R)).abs();
    let dy = (v - v.clamp(R, 1.0 - R)).abs();
    dx.hypot(dy) <= R
}

fn in_speaker(u: f32, v: f32, muted: bool) -> bool {
    let dy = (v - 0.5).abs();
    let body = (0.14..0.32).contains(&u) && dy < 0.13;
    let cone = (0.28..0.5).contains(&u) && dy < 0.13 + (u - 0.28) * 0.9;
    let mark = if muted {
        let dx = (u - 0.72).abs();
        dx < 0.15 && (dx - dy).abs() < 0.07
    } else {
        let r = (u - 0.45).hypot(v - 0.5);
        u > 0.56
            && dy < (u - 0.45) * 1.2
            && ((0.15..0.23).contains(&r) || (0.32..0.40).contains(&r))
    };
    body || cone || mark
}

const PROMPT: &str = "Press the new key, for example F8 or Ctrl+Alt+M.\n\nEsc to cancel.";

thread_local! {
    static PICKER: Cell<Option<HWND>> = const { Cell::new(None) };
    static PICKER_TEXT: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Opens the "press a key" window. The choice arrives at `owner` as `WM_HOTKEY_PICKED`.
pub fn open_picker(owner: HWND) -> Result<()> {
    if let Some(open) = PICKER.get() {
        let _ = unsafe { SetForegroundWindow(open) };
        return Ok(());
    }
    PICKER_TEXT.set(PROMPT.to_owned());
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        // Registering twice fails harmlessly.
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(picker_proc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: GetSysColorBrush(COLOR_WINDOW),
            lpszClassName: w!("HushPicker"),
            ..Default::default()
        });
        let scale = |n: i32| n * GetDpiForSystem() as i32 / 96;
        let (width, height) = (scale(360), scale(150));
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            w!("HushPicker"),
            w!("Hush: change hotkey"),
            WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
            (GetSystemMetrics(SM_CXSCREEN) - width) / 2,
            (GetSystemMetrics(SM_CYSCREEN) - height) / 2,
            width,
            height,
            Some(owner),
            None,
            Some(instance),
            None,
        )?;
        PICKER.set(Some(hwnd));
        let _ = SetForegroundWindow(hwnd);
    }
    Ok(())
}

/// Closes the picker. Returns whether it was open.
pub fn close_picker() -> bool {
    match PICKER.get() {
        Some(hwnd) => unsafe { DestroyWindow(hwnd) }.is_ok(),
        None => false,
    }
}

fn held_modifiers() -> HOT_KEY_MODIFIERS {
    [
        (VK_CONTROL, MOD_CONTROL),
        (VK_MENU, MOD_ALT),
        (VK_SHIFT, MOD_SHIFT),
        (VK_LWIN, MOD_WIN),
        (VK_RWIN, MOD_WIN),
    ]
    .into_iter()
    .filter(|(vk, _)| unsafe { GetKeyState(vk.0.into()) } < 0)
    .fold(HOT_KEY_MODIFIERS(0), |all, (_, flag)| all | flag)
}

extern "system" fn picker_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let vk = wparam.0 as u16;
                if [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN].iter().any(|k| k.0 == vk) {
                    return LRESULT(0);
                }
                if vk == VK_ESCAPE.0 {
                    let _ = DestroyWindow(hwnd);
                    return LRESULT(0);
                }
                match Hotkey::new(held_modifiers(), vk) {
                    Ok(hotkey) => {
                        if let Ok(owner) = GetWindow(hwnd, GW_OWNER) {
                            let picked = WPARAM(hotkey.pack());
                            let _ = PostMessageW(Some(owner), WM_HOTKEY_PICKED, picked, LPARAM(0));
                        }
                        let _ = DestroyWindow(hwnd);
                    }
                    Err(reason) => {
                        PICKER_TEXT.set(format!("{reason}\n\nEsc to cancel."));
                        let _ = InvalidateRect(Some(hwnd), None, true);
                    }
                }
                LRESULT(0)
            }
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut paint);
                let mut area = RECT::default();
                let _ = GetClientRect(hwnd, &mut area);
                area.top += (area.bottom - area.top) / 4;
                let old = SelectObject(dc, GetStockObject(DEFAULT_GUI_FONT));
                SetBkMode(dc, TRANSPARENT);
                SetTextColor(dc, COLORREF(0));
                let mut text: Vec<u16> = PICKER_TEXT.with_borrow(|t| t.encode_utf16().collect());
                DrawTextW(dc, &mut text, &mut area, DT_CENTER | DT_WORDBREAK | DT_NOPREFIX);
                SelectObject(dc, old);
                let _ = EndPaint(hwnd, &paint);
                LRESULT(0)
            }
            WM_DESTROY => {
                PICKER.set(None);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}
