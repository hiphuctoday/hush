//! Parsing, formatting and registering the global hotkey.

use std::fmt;
use std::str::FromStr;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotkey {
    /// `MOD_*` flags, without `MOD_NOREPEAT`.
    mods: u16,
    vk: u16,
}

const F1: u16 = 0x70;
const F8: u16 = 0x77;
const F12: u16 = 0x7B;
const F24: u16 = 0x87;

const MODS: [(&str, HOT_KEY_MODIFIERS); 4] = [
    ("Ctrl", MOD_CONTROL),
    ("Alt", MOD_ALT),
    ("Shift", MOD_SHIFT),
    ("Win", MOD_WIN),
];

/// Keys that don't type text, so they can be used on their own.
const NAMED: [(&str, u16); 26] = [
    ("Pause", 0x13),
    ("PageUp", 0x21),
    ("PageDown", 0x22),
    ("End", 0x23),
    ("Home", 0x24),
    ("Left", 0x25),
    ("Up", 0x26),
    ("Right", 0x27),
    ("Down", 0x28),
    ("Insert", 0x2D),
    ("Delete", 0x2E),
    ("ScrollLock", 0x91),
    ("Num0", 0x60),
    ("Num1", 0x61),
    ("Num2", 0x62),
    ("Num3", 0x63),
    ("Num4", 0x64),
    ("Num5", 0x65),
    ("Num6", 0x66),
    ("Num7", 0x67),
    ("Num8", 0x68),
    ("Num9", 0x69),
    ("NumMultiply", 0x6A),
    ("NumAdd", 0x6B),
    ("NumSubtract", 0x6D),
    ("NumDivide", 0x6F),
];

impl Default for Hotkey {
    fn default() -> Self {
        Self { mods: 0, vk: F8 }
    }
}

impl Hotkey {
    pub fn new(mods: HOT_KEY_MODIFIERS, vk: u16) -> Result<Self, &'static str> {
        if vk == F12 {
            return Err("F12 is reserved by Windows. Try another key.");
        }
        let types_text = is_letter_or_digit(vk);
        if !types_text && !(F1..=F24).contains(&vk) && !NAMED.iter().any(|(_, k)| *k == vk) {
            return Err("That key isn't supported. Try another one.");
        }
        if types_text && (mods & (MOD_CONTROL | MOD_ALT | MOD_WIN)).0 == 0 {
            return Err("Add Ctrl or Alt, or you couldn't type that key.");
        }
        Ok(Self {
            mods: mods.0 as u16,
            vk,
        })
    }

    /// Registers the key. Fails if another program already uses it.
    pub fn register(self, hwnd: HWND, id: i32) -> windows::core::Result<()> {
        let mods = HOT_KEY_MODIFIERS(self.mods.into()) | MOD_NOREPEAT;
        unsafe { RegisterHotKey(Some(hwnd), id, mods, self.vk.into()) }
    }

    /// Packs the key into one message parameter.
    pub fn pack(self) -> usize {
        usize::from(self.mods) << 16 | usize::from(self.vk)
    }

    pub fn unpack(value: usize) -> Result<Self, &'static str> {
        Self::new(HOT_KEY_MODIFIERS((value >> 16) as u32), value as u16)
    }
}

fn is_letter_or_digit(vk: u16) -> bool {
    u8::try_from(vk).is_ok_and(|c| c.is_ascii_digit() || c.is_ascii_uppercase())
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        for (name, flag) in MODS {
            if u32::from(self.mods) & flag.0 != 0 {
                write!(f, "{name}+")?;
            }
        }
        if let Some((name, _)) = NAMED.iter().find(|(_, vk)| *vk == self.vk) {
            f.write_str(name)
        } else if is_letter_or_digit(self.vk) {
            write!(f, "{}", self.vk as u8 as char)
        } else {
            write!(f, "F{}", self.vk - F1 + 1)
        }
    }
}

impl FromStr for Hotkey {
    type Err = &'static str;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut parts: Vec<&str> = s.split('+').map(str::trim).collect();
        let key = parts.pop().unwrap_or_default().to_ascii_uppercase();
        let mut mods = HOT_KEY_MODIFIERS(0);
        for part in parts {
            let (_, flag) = MODS
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(part))
                .ok_or("Unknown modifier key.")?;
            mods |= *flag;
        }
        let vk = if let [c] = key.as_bytes()
            && c.is_ascii_alphanumeric()
        {
            u16::from(*c)
        } else if let Some((_, vk)) = NAMED.iter().find(|(n, _)| n.eq_ignore_ascii_case(&key)) {
            *vk
        } else {
            key.strip_prefix('F')
                .and_then(|n| n.parse::<u16>().ok())
                .filter(|n| (1..=24).contains(n))
                .map(|n| F1 + n - 1)
                .ok_or("Unknown key.")?
        };
        Self::new(mods, vk)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        for text in [
            "F8",
            "F24",
            "Ctrl+Alt+M",
            "Ctrl+Shift+5",
            "Pause",
            "Alt+Num0",
            "Win+Home",
        ] {
            let key: Hotkey = text.parse().unwrap();
            assert_eq!(key.to_string(), text);
            assert_eq!(Hotkey::unpack(key.pack()), Ok(key));
        }
    }

    #[test]
    fn accepts_any_case_and_spaces() {
        let key: Hotkey = " ctrl + alt + m ".parse().unwrap();
        assert_eq!(key.to_string(), "Ctrl+Alt+M");
        assert_eq!("f8".parse(), Ok(Hotkey::default()));
    }

    #[test]
    fn rejects_bad_keys() {
        for text in [
            "", "F0", "F12", "Ctrl+F12", "F25", "M", "Shift+M", "5", "Foo+F8", "Ctrl+", "é",
        ] {
            assert!(text.parse::<Hotkey>().is_err(), "{text} was accepted");
        }
    }
}
