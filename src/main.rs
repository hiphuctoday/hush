//! Hush: mute and unmute Valorant with one key.

#![cfg_attr(not(test), windows_subsystem = "windows")]

mod audio;
mod config;
mod hotkey;
mod tray;

use audio::VALORANT;
use hotkey::Hotkey;
use std::cell::{Cell, OnceCell};
use tray::Tray;
use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_SYSTEM_AWARE, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::UnregisterHotKey;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Result, w};

struct App {
    hwnd: HWND,
    tray: Tray,
    /// The registered key and its ID, or `None` if registration failed.
    hotkey: Cell<Option<(Hotkey, i32)>>,
    /// Hush muted the game and hasn't unmuted it since.
    muted_by_us: Cell<bool>,
    /// Explorer sends this when the taskbar restarts and loses our icon.
    taskbar_created: u32,
}

// Everything runs on one thread. Fields use `Cell` because menus and message
// boxes run their own message loop, so the window procedure can be re-entered.
thread_local! {
    static APP: OnceCell<App> = const { OnceCell::new() };
}

impl App {
    fn hotkey_text(&self) -> String {
        self.hotkey
            .get()
            .map_or("no hotkey".into(), |(key, _)| key.to_string())
    }

    /// Updates the icon from the real mute state, and returns that state.
    fn refresh(&self) -> bool {
        let muted = audio::is_muted(VALORANT).ok().flatten().unwrap_or(false);
        self.show(muted);
        muted
    }

    fn show(&self, muted: bool) {
        let state = if muted {
            "Valorant muted"
        } else {
            "Valorant not muted"
        };
        self.tray
            .show(muted, &format!("Hush: {state} ({})", self.hotkey_text()));
    }

    fn toggle(&self) {
        match audio::toggle(VALORANT) {
            Ok(Some(muted)) => {
                self.muted_by_us.set(muted);
                self.show(muted);
            }
            Ok(None) => {
                self.show(false);
                self.tray
                    .notify("Valorant isn't playing any sound right now.");
            }
            Err(e) => {
                self.refresh();
                self.tray
                    .notify(&format!("Couldn't change the sound: {}", e.message()));
            }
        }
    }

    fn change_hotkey(&self, new: Hotkey) {
        let old = self.hotkey.get();
        if old.is_some_and(|(key, _)| key == new) {
            return;
        }
        // Register the new key before releasing the old one, so a failure loses nothing.
        let id = old.map_or(1, |(_, id)| 3 - id);
        if new.register(self.hwnd, id).is_err() {
            self.tray.notify(&format!(
                "{new} is used by another program. Pick another key."
            ));
            return;
        }
        if let Some((_, old_id)) = old {
            let _ = unsafe { UnregisterHotKey(Some(self.hwnd), old_id) };
        }
        self.hotkey.set(Some((new, id)));
        self.refresh();
        match config::save(new) {
            Ok(()) => self.tray.notify(&format!("Hotkey is now {new}.")),
            Err(e) => self
                .tray
                .notify(&format!("{new} works now, but couldn't be saved: {e}")),
        }
    }

    fn menu(&self) {
        let muted = self.refresh();
        let startup = config::starts_with_windows();
        match tray::show_menu(self.hwnd, muted, &self.hotkey_text(), startup) {
            Ok(tray::CMD_TOGGLE) => self.toggle(),
            Ok(tray::CMD_HOTKEY) => {
                if let Err(e) = tray::open_picker(self.hwnd) {
                    self.tray
                        .notify(&format!("Couldn't open the window: {}", e.message()));
                }
            }
            Ok(tray::CMD_STARTUP) => {
                if let Err(e) = config::set_starts_with_windows(!startup) {
                    self.tray
                        .notify(&format!("Couldn't change the setting: {}", e.message()));
                }
            }
            Ok(tray::CMD_QUIT) => {
                let _ = unsafe { DestroyWindow(self.hwnd) };
            }
            _ => {}
        }
    }

    /// Windows remembers a muted app, so don't leave the game silent.
    fn restore_sound(&self) {
        if self.muted_by_us.replace(false) {
            let _ = audio::set_muted(VALORANT, false);
        }
    }
}

extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let handled = APP.with(|cell| {
        // Not set yet while the window is being created.
        let Some(app) = cell.get() else { return false };
        match msg {
            // Pressing the current key in the picker arrives here: keep it as it is.
            WM_HOTKEY => {
                if !tray::close_picker() {
                    app.toggle();
                }
            }
            tray::WM_TRAY => {
                if matches!(lparam.0 as u32, WM_RBUTTONUP | WM_LBUTTONUP) {
                    app.menu();
                }
            }
            tray::WM_HOTKEY_PICKED => {
                if let Ok(key) = Hotkey::unpack(wparam.0) {
                    app.change_hotkey(key);
                }
            }
            WM_ENDSESSION if wparam.0 != 0 => app.restore_sound(),
            WM_DESTROY => {
                app.restore_sound();
                app.tray.remove();
                unsafe { PostQuitMessage(0) };
            }
            _ if msg == app.taskbar_created => {
                app.refresh();
            }
            _ => return false,
        }
        true
    });
    if handled {
        LRESULT(0)
    } else {
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }
}

fn run() -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
        // Held until the process exits.
        let _instance_lock = CreateMutexW(None, false, w!("Local\\HushValorantMute"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let text = w!("Hush is already running. Look for its icon in the taskbar tray.");
            MessageBoxW(None, text, w!("Hush"), MB_OK | MB_ICONINFORMATION);
            return Ok(());
        }
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;

        let instance = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: w!("HushMain"),
            ..Default::default()
        });
        // A normal window that is never shown; message-only windows miss TaskbarCreated.
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("HushMain"),
            w!("Hush"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )?;

        let loaded = config::load();
        let key = loaded.unwrap_or_default();
        let registered = key.register(hwnd, 1).is_ok();
        let app = App {
            hwnd,
            tray: Tray::new(hwnd)?,
            hotkey: Cell::new(registered.then_some((key, 1))),
            muted_by_us: Cell::new(false),
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
        };
        app.refresh();
        if !registered {
            app.tray.notify(&format!(
                "{key} is used by another program. Right-click the Hush icon to pick another key."
            ));
        } else if loaded.is_err() {
            app.tray.notify(&format!(
                "The saved hotkey isn't valid, so Hush is using {key}."
            ));
        }
        APP.with(|cell| {
            let _ = cell.set(app);
        });

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        let text = HSTRING::from(format!("Hush couldn't start: {e}"));
        unsafe { MessageBoxW(None, &text, w!("Hush"), MB_OK | MB_ICONERROR) };
    }
}
