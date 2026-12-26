//! The saved settings, and "Start with Windows".

use crate::hotkey::Hotkey;
use std::path::PathBuf;
use std::{env, fs, io};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::core::{HSTRING, PCWSTR, Result, w};

const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const RUN_VALUE: PCWSTR = w!("Hush");

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
    pub hotkey: Hotkey,
    pub check_for_updates: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self { hotkey: Hotkey::default(), check_for_updates: true }
    }
}

/// Where Hush keeps its files.
pub fn folder() -> Option<PathBuf> {
    Some(PathBuf::from(env::var_os("APPDATA")?).join("Hush"))
}

fn path() -> Option<PathBuf> {
    Some(folder()?.join("config.txt"))
}

/// The saved settings, and whether the saved hotkey was valid.
pub fn load() -> (Config, bool) {
    let text = path().and_then(|p| fs::read_to_string(p).ok());
    parse(&text.unwrap_or_default())
}

fn parse(text: &str) -> (Config, bool) {
    let mut config = Config::default();
    let mut valid = true;
    for (name, value) in text.lines().filter_map(|line| line.split_once('=')) {
        match name.trim() {
            "hotkey" => match value.parse() {
                Ok(hotkey) => config.hotkey = hotkey,
                Err(_) => valid = false,
            },
            "check_for_updates" => config.check_for_updates = value.trim() != "no",
            _ => {}
        }
    }
    (config, valid)
}

fn format(config: Config) -> String {
    let updates = if config.check_for_updates { "yes" } else { "no" };
    format!("hotkey={}\ncheck_for_updates={updates}\n", config.hotkey)
}

pub fn save(config: Config) -> io::Result<()> {
    let path = path().ok_or(io::ErrorKind::NotFound)?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(path, format(config))
}

fn run_command() -> Option<String> {
    Some(format!("\"{}\"", env::current_exe().ok()?.display()))
}

/// True only if Windows starts this copy of Hush, not one at an old path.
pub fn starts_with_windows() -> bool {
    let mut buffer = [0u16; 1024];
    let mut bytes = size_of_val(&buffer) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            RUN_VALUE,
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    let len = (bytes as usize / 2).saturating_sub(1).min(buffer.len());
    status == ERROR_SUCCESS && run_command() == Some(String::from_utf16_lossy(&buffer[..len]))
}

pub fn set_starts_with_windows(on: bool) -> Result<()> {
    let status = if on {
        let command = HSTRING::from(run_command().unwrap_or_default());
        // HSTRING is null-terminated; the size must include the terminator.
        let bytes = (command.len() + 1) * 2;
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN_KEY,
                RUN_VALUE,
                REG_SZ.0,
                Some(command.as_ptr().cast()),
                bytes as u32,
            )
        }
    } else {
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE) }
    };
    status.ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let config = Config { hotkey: "Ctrl+Alt+M".parse().unwrap(), check_for_updates: false };
        assert_eq!(parse(&format(config)), (config, true));
        assert_eq!(parse(&format(Config::default())), (Config::default(), true));
    }

    #[test]
    fn reads_files_from_version_0_1() {
        let (config, valid) = parse("hotkey=F9\r\n");
        assert_eq!((config.hotkey.to_string().as_str(), valid), ("F9", true));
        assert!(config.check_for_updates);
    }

    #[test]
    fn a_bad_hotkey_keeps_the_other_settings() {
        let (config, valid) = parse("hotkey=banana\ncheck_for_updates = no");
        assert_eq!((config.hotkey, config.check_for_updates), (Hotkey::default(), false));
        assert!(!valid);
        assert_eq!(parse(""), (Config::default(), true));
    }
}
