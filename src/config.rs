//! The saved hotkey, and the "Start with Windows" setting.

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

fn path() -> Option<PathBuf> {
    Some(
        PathBuf::from(env::var_os("APPDATA")?)
            .join("Hush")
            .join("config.txt"),
    )
}

/// The saved hotkey, or F8 if none is saved. `Err` means the file has a bad value.
pub fn load() -> std::result::Result<Hotkey, &'static str> {
    match path().and_then(|p| fs::read_to_string(p).ok()) {
        Some(text) => parse(&text),
        None => Ok(Hotkey::default()),
    }
}

fn parse(text: &str) -> std::result::Result<Hotkey, &'static str> {
    text.lines()
        .filter_map(|line| line.split_once('='))
        .find(|(name, _)| name.trim() == "hotkey")
        .map_or(Ok(Hotkey::default()), |(_, value)| value.parse())
}

pub fn save(hotkey: Hotkey) -> io::Result<()> {
    let path = path().ok_or(io::ErrorKind::NotFound)?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(path, format!("hotkey={hotkey}\n"))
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
    fn reads_hotkey() {
        assert_eq!(
            parse("hotkey=Ctrl+Alt+M\r\n").unwrap().to_string(),
            "Ctrl+Alt+M"
        );
        assert_eq!(parse("other=1\nhotkey = F9").unwrap().to_string(), "F9");
    }

    #[test]
    fn defaults_or_reports_bad_values() {
        assert_eq!(parse(""), Ok(Hotkey::default()));
        assert!(parse("hotkey=banana").is_err());
    }
}
