//! Mutes an app through the same per-app switch the Windows volume mixer uses.
//!
//! The app is found by name in a process snapshot. Hush never opens a handle to it.

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Media::Audio::{
    AudioSessionStateExpired, DEVICE_STATE_ACTIVE, IAudioSessionControl2, IAudioSessionManager2,
    IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::core::{Interface, Result};

pub const VALORANT: &str = "VALORANT-Win64-Shipping.exe";

/// Whether the app is muted, or `None` if it has no audio session.
/// Counts as muted only when every session is muted.
pub fn is_muted(exe: &str) -> Result<Option<bool>> {
    let states = sessions(exe)?
        .iter()
        .map(|s| unsafe { s.GetMute() }.map(|m| m.as_bool()))
        .collect::<Result<Vec<_>>>()?;
    Ok(all_muted(&states))
}

/// Flips the mute state. Returns the new state, or `None` if there is no audio session.
pub fn toggle(exe: &str) -> Result<Option<bool>> {
    let Some(muted) = is_muted(exe)? else {
        return Ok(None);
    };
    set_muted(exe, !muted)?;
    Ok(Some(!muted))
}

pub fn set_muted(exe: &str, muted: bool) -> Result<()> {
    // Try every session before reporting a failure.
    let mut result = Ok(());
    for session in sessions(exe)? {
        let r = unsafe { session.SetMute(muted, std::ptr::null()) };
        result = result.and(r);
    }
    result
}

/// Whether the app is open, with or without sound.
pub fn is_running(exe: &str) -> bool {
    process_ids(exe).is_ok_and(|pids| !pids.is_empty())
}

fn all_muted(states: &[bool]) -> Option<bool> {
    (!states.is_empty()).then(|| states.iter().all(|m| *m))
}

fn sessions(exe: &str) -> Result<Vec<ISimpleAudioVolume>> {
    let pids = process_ids(exe)?;
    if pids.is_empty() {
        return Ok(Vec::new());
    }
    Ok(all_sessions()?
        .into_iter()
        .filter(|(pid, _)| pids.contains(pid))
        .map(|(_, volume)| volume)
        .collect())
}

/// Live sessions on all active output devices, with their process IDs.
fn all_sessions() -> Result<Vec<(u32, ISimpleAudioVolume)>> {
    let mut found = Vec::new();
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let devices = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for i in 0..devices.GetCount()? {
            // A device can disappear while we look; skip it and carry on.
            let Ok(list) = devices
                .Item(i)
                .and_then(|d| d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None))
                .and_then(|m| m.GetSessionEnumerator())
            else {
                continue;
            };
            for j in 0..list.GetCount().unwrap_or(0) {
                let Ok(control) =
                    list.GetSession(j).and_then(|s| s.cast::<IAudioSessionControl2>())
                else {
                    continue;
                };
                if control.GetState() == Ok(AudioSessionStateExpired) {
                    continue;
                }
                if let (Ok(pid), Ok(volume)) = (control.GetProcessId(), control.cast()) {
                    found.push((pid, volume));
                }
            }
        }
    }
    Ok(found)
}

fn process_ids(exe: &str) -> Result<Vec<u32>> {
    let mut pids = Vec::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?;
        let mut entry =
            PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let name = &entry.szExeFile;
            let len = name.iter().position(|c| *c == 0).unwrap_or(name.len());
            if String::from_utf16_lossy(&name[..len]).eq_ignore_ascii_case(exe) {
                pids.push(entry.th32ProcessID);
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    Ok(pids)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use windows::Win32::Media::Audio::{PlaySoundW, SND_MEMORY, SND_NODEFAULT, SND_SYNC};
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows::core::PCWSTR;

    const HELPER: &str = "hush-audio-helper.exe";
    const HELPER_ENV: &str = "HUSH_AUDIO_HELPER";

    #[test]
    fn mixed_sessions_count_as_unmuted() {
        assert_eq!(all_muted(&[]), None);
        assert_eq!(all_muted(&[false]), Some(false));
        assert_eq!(all_muted(&[true, false]), Some(false));
        assert_eq!(all_muted(&[true, true]), Some(true));
    }

    #[test]
    fn missing_app_has_no_state() {
        assert_eq!(is_muted("no-such-app-hush.exe").unwrap(), None);
        assert_eq!(toggle("no-such-app-hush.exe").unwrap(), None);
        assert!(!is_running("no-such-app-hush.exe"));
    }

    /// Not a real test: the body of the helper process started below.
    #[test]
    #[ignore = "helper for mutes_only_the_named_app"]
    fn helper_plays_quiet_tone() {
        if std::env::var_os(HELPER_ENV).is_none() {
            return;
        }
        let rate = 8000u32;
        let samples = rate * 10;
        let mut wav = Vec::new();
        wav.extend(b"RIFF");
        wav.extend((36 + samples * 2).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(rate.to_le_bytes());
        wav.extend((rate * 2).to_le_bytes());
        wav.extend(2u16.to_le_bytes());
        wav.extend(16u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend((samples * 2).to_le_bytes());
        for i in 0..samples {
            let level: i16 = if i / 10 % 2 == 0 { 20 } else { -20 };
            wav.extend(level.to_le_bytes());
        }
        let flags = SND_MEMORY | SND_SYNC | SND_NODEFAULT;
        assert!(unsafe { PlaySoundW(PCWSTR(wav.as_ptr().cast()), None, flags) }.as_bool());
    }

    #[test]
    #[ignore = "needs an audio output device"]
    fn mutes_only_the_named_app() {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap() };
        let dir = std::env::temp_dir().join(format!("hush-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join(HELPER);
        std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
        let mut child = std::process::Command::new(&exe)
            .args(["--ignored", "--exact", "audio::tests::helper_plays_quiet_tone"])
            .env(HELPER_ENV, "1")
            .spawn()
            .unwrap();

        let outcome = std::panic::catch_unwind(|| {
            let start = Instant::now();
            while is_muted(HELPER).unwrap().is_none() {
                assert!(start.elapsed() < Duration::from_secs(5), "no audio session");
                std::thread::sleep(Duration::from_millis(50));
            }
            let helper = process_ids(HELPER).unwrap();
            let others = || -> Vec<(u32, bool)> {
                all_sessions()
                    .unwrap()
                    .into_iter()
                    .filter(|(pid, _)| !helper.contains(pid))
                    .map(|(pid, v)| (pid, unsafe { v.GetMute() }.unwrap().as_bool()))
                    .collect()
            };
            let before = others();
            set_muted(HELPER, false).unwrap();
            assert_eq!(toggle(HELPER).unwrap(), Some(true));
            assert_eq!(is_muted(HELPER).unwrap(), Some(true));
            assert_eq!(others(), before);
            assert_eq!(toggle(HELPER).unwrap(), Some(false));
            assert_eq!(is_muted(HELPER).unwrap(), Some(false));
        });
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(&dir);
        outcome.unwrap();
    }
}
