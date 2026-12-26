//! Hush: mute and unmute Valorant with one key.

#![cfg_attr(not(test), windows_subsystem = "windows")]

mod audio;
mod config;
mod download;
mod hotkey;
mod tray;
mod update;

use audio::VALORANT;
use config::Config;
use hotkey::Hotkey;
use std::cell::{Cell, OnceCell};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tray::Tray;
use update::{State, Update};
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
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result, w};

const UPDATE_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
/// How often to see whether a check is due and no game is running.
const UPDATE_TIMER_MS: u32 = 10 * 60 * 1000;

struct App {
    hwnd: HWND,
    tray: Tray,
    /// The registered key and its ID, or `None` if registration failed.
    hotkey: Cell<Option<(Hotkey, i32)>>,
    config: Cell<Config>,
    update: Arc<Mutex<State>>,
    update_checked: Cell<Option<Instant>>,
    /// The user asked for this check, so tell them the result whatever it is.
    update_asked: Cell<bool>,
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
        self.hotkey.get().map_or("no hotkey".into(), |(key, _)| key.to_string())
    }

    /// Updates the icon from the real mute state, and returns that state.
    fn refresh(&self) -> bool {
        let muted = audio::is_muted(VALORANT).ok().flatten().unwrap_or(false);
        self.show(muted);
        muted
    }

    fn show(&self, muted: bool) {
        let state = if muted { "Valorant muted" } else { "Valorant not muted" };
        self.tray.show(muted, &format!("Hush: {state} ({})", self.hotkey_text()));
    }

    fn toggle(&self) {
        match audio::toggle(VALORANT) {
            Ok(Some(muted)) => {
                self.muted_by_us.set(muted);
                self.show(muted);
            }
            Ok(None) => {
                self.show(false);
                self.tray.notify("Valorant isn't playing any sound right now.");
            }
            Err(e) => {
                self.refresh();
                self.tray.notify(&format!("Couldn't change the sound: {}", e.message()));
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
            self.tray.notify(&format!("{new} is used by another program. Pick another key."));
            return;
        }
        if let Some((_, old_id)) = old {
            let _ = unsafe { UnregisterHotKey(Some(self.hwnd), old_id) };
        }
        self.hotkey.set(Some((new, id)));
        self.refresh();
        if self.save(Config { hotkey: new, ..self.config.get() }) {
            self.tray.notify(&format!("Hotkey is now {new}."));
        }
    }

    /// Uses the settings, and returns whether they could be saved too.
    fn save(&self, config: Config) -> bool {
        self.config.set(config);
        let result = config::save(config);
        if let Err(e) = &result {
            self.tray.notify(&format!("The change works now, but couldn't be saved: {e}"));
        }
        result.is_ok()
    }

    /// Runs `work` on another thread. `WM_UPDATE` arrives when its result is stored.
    fn update_in_background(&self, during: State, work: impl FnOnce() -> State + Send + 'static) {
        *self.update.lock().unwrap() = during;
        let state = self.update.clone();
        // A window handle is only a number, but isn't marked as safe to send.
        let hwnd = self.hwnd.0 as usize;
        thread::spawn(move || {
            let result = work();
            *state.lock().unwrap() = result;
            let hwnd = HWND(hwnd as *mut _);
            let _ = unsafe { PostMessageW(Some(hwnd), tray::WM_UPDATE, WPARAM(0), LPARAM(0)) };
        });
    }

    fn check_for_updates(&self, asked: bool) {
        self.update_checked.set(Some(Instant::now()));
        self.update_asked.set(asked);
        self.update_in_background(State::Checking, update::check);
    }

    /// The daily check. It waits while Valorant is open, so it never disturbs a game.
    fn check_if_due(&self) {
        let due = self.update_checked.get().is_none_or(|at| at.elapsed() > UPDATE_INTERVAL);
        let idle = matches!(
            *self.update.lock().unwrap(),
            State::Unknown | State::UpToDate | State::CheckFailed(_) | State::Available(_)
        );
        if due && idle && self.config.get().check_for_updates && !audio::is_running(VALORANT) {
            self.check_for_updates(false);
        }
    }

    fn install_update(&self, new: Update) {
        if !update::is_installed() {
            let page = HSTRING::from(update::RELEASES);
            let none = PCWSTR::null();
            unsafe { ShellExecuteW(None, w!("open"), &page, none, none, SW_SHOWNORMAL) };
            return;
        }
        self.tray.notify(&format!("Downloading version {}. Hush will restart.", new.version));
        self.update_in_background(State::Downloading(new.clone()), move || {
            let result = config::folder()
                .ok_or_else(|| anyhow::anyhow!("could not find the settings folder"))
                .and_then(|folder| update::start(&new, &folder));
            match result {
                Ok(()) => State::Closing,
                Err(e) => State::Failed(new, format!("{e:#}")),
            }
        });
    }

    /// Reports the result of a check or download.
    fn update_changed(&self) {
        let state = self.update.lock().unwrap().clone();
        let asked = self.update_asked.replace(false);
        match state {
            State::Available(new) => self.tray.notify(&format!(
                "Version {} is available. Click the Hush icon to get it.",
                new.version
            )),
            State::Failed(_, error) => {
                self.tray.notify(&format!("The update didn't work: {error}."));
            }
            State::UpToDate if asked => {
                self.tray.notify(&format!("Hush {} is up to date.", update::CURRENT));
            }
            State::CheckFailed(error) if asked => {
                self.tray.notify(&format!("Couldn't check for updates: {error}."));
            }
            State::Closing => {
                let _ = unsafe { DestroyWindow(self.hwnd) };
            }
            _ => {}
        }
    }

    fn update_clicked(&self) {
        let state = self.update.lock().unwrap().clone();
        match state {
            State::Available(new) | State::Failed(new, _) => self.install_update(new),
            State::Unknown | State::UpToDate | State::CheckFailed(_) => {
                self.check_for_updates(true);
            }
            State::Checking | State::Downloading(_) | State::Closing => {}
        }
    }

    /// Text of the update menu item, and whether it can be clicked.
    fn update_item(&self) -> (String, bool) {
        match &*self.update.lock().unwrap() {
            State::Available(new) | State::Failed(new, _) => {
                let verb = if update::is_installed() { "Update to" } else { "Download" };
                (format!("{verb} version {}", new.version), true)
            }
            State::Checking => ("Checking for updates...".into(), false),
            State::Downloading(new) => (format!("Downloading version {}...", new.version), false),
            State::Closing => ("Updating...".into(), false),
            State::Unknown | State::UpToDate | State::CheckFailed(_) => {
                (format!("Check for updates\t{}", update::CURRENT), true)
            }
        }
    }

    fn menu(&self) {
        let muted = self.refresh();
        let startup = config::starts_with_windows();
        let config = self.config.get();
        let (update, clickable) = self.update_item();
        let items = tray::Menu {
            muted,
            hotkey: &self.hotkey_text(),
            startup,
            update: (&update, clickable),
            auto_update: config.check_for_updates,
        };
        match tray::show_menu(self.hwnd, &items) {
            Ok(tray::CMD_TOGGLE) => self.toggle(),
            Ok(tray::CMD_HOTKEY) => {
                if let Err(e) = tray::open_picker(self.hwnd) {
                    self.tray.notify(&format!("Couldn't open the window: {}", e.message()));
                }
            }
            Ok(tray::CMD_STARTUP) => {
                if let Err(e) = config::set_starts_with_windows(!startup) {
                    self.tray.notify(&format!("Couldn't change the setting: {}", e.message()));
                }
            }
            Ok(tray::CMD_UPDATE) => self.update_clicked(),
            Ok(tray::CMD_AUTO_UPDATE) => {
                let check_for_updates = !config.check_for_updates;
                self.save(Config { check_for_updates, ..self.config.get() });
                self.check_if_due();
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
            tray::WM_UPDATE => app.update_changed(),
            WM_TIMER => app.check_if_due(),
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
    if handled { LRESULT(0) } else { unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) } }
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

        let (config, valid) = config::load();
        let key = config.hotkey;
        let registered = key.register(hwnd, 1).is_ok();
        let app = App {
            hwnd,
            tray: Tray::new(hwnd)?,
            hotkey: Cell::new(registered.then_some((key, 1))),
            config: Cell::new(config),
            update: Arc::default(),
            update_checked: Cell::new(None),
            update_asked: Cell::new(false),
            muted_by_us: Cell::new(false),
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
        };
        app.refresh();
        if !registered {
            app.tray.notify(&format!(
                "{key} is used by another program. Right-click the Hush icon to pick another key."
            ));
        } else if !valid {
            app.tray.notify(&format!("The saved hotkey isn't valid, so Hush is using {key}."));
        }
        if let Some(folder) = config::folder() {
            update::clean_up(&folder);
        }
        app.check_if_due();
        APP.with(|cell| {
            let _ = cell.set(app);
        });
        SetTimer(Some(hwnd), 1, UPDATE_TIMER_MS, None);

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
