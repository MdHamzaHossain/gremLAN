//! Windows keyboard codes to Linux evdev codes.
//!
//! The wire carries evdev codes (D-12), so the Windows sender converts each key once, here. We map
//! the **physical key** (the scan code), not the character: the receiver's own keyboard layout
//! turns it into a letter, so both machines must use the same layout for text to match.
//!
//! Sources: evdev numbers from linux/input-event-codes.h; Windows scan codes from Microsoft's
//! "Keyboard Scan Code Specification" (set 1). Plain codes 0x01..=0x53 are equal in both,
//! because evdev was numbered after set 1.
//!
//! This file has no Windows calls, so its tests run on every OS.

// Windows virtual-key codes that need special care (winuser.h).
const VK_PAUSE: u16 = 0x13;
const VK_NUMLOCK: u16 = 0x90;

// evdev codes used by name below (linux/input-event-codes.h).
const KEY_NUMLOCK: u16 = 69;
const KEY_PAUSE: u16 = 119;

/// Convert one key from a Windows low-level keyboard hook to its evdev code.
///
/// `scan` and `extended` come from `KBDLLHOOKSTRUCT` (`scanCode`, and the `LLKHF_EXTENDED` flag,
/// which means the key sent an `E0` prefix). `vk` is `vkCode`. Returns `None` for keys we don't
/// know or must drop; a dropped key is never guessed.
pub fn windows_to_evdev(scan: u16, extended: bool, vk: u16) -> Option<u16> {
    // Pause and NumLock share scan code 0x45 and Windows reports their extended flag
    // inconsistently, so the virtual-key code decides.
    if vk == VK_PAUSE {
        return Some(KEY_PAUSE);
    }
    if vk == VK_NUMLOCK {
        return Some(KEY_NUMLOCK);
    }
    if extended {
        extended_to_evdev(scan)
    } else {
        plain_to_evdev(scan)
    }
}

fn plain_to_evdev(scan: u16) -> Option<u16> {
    match scan {
        // Esc, digits, letters, punctuation, F1-F10, keypad: identical numbering.
        0x01..=0x53 => Some(scan),
        0x54 => Some(99),                         // Alt+SysRq -> KEY_SYSRQ
        0x56 => Some(86),  // KEY_102ND (the extra key left of Z on ISO keyboards)
        0x57 => Some(87),  // KEY_F11
        0x58 => Some(88),  // KEY_F12
        0x59 => Some(117), // KEY_KPEQUAL
        0x64..=0x6e => Some(183 + (scan - 0x64)), // KEY_F13..KEY_F23
        0x76 => Some(194), // KEY_F24
        0x70 => Some(93),  // KEY_KATAKANAHIRAGANA
        0x73 => Some(89),  // KEY_RO
        0x79 => Some(92),  // KEY_HENKAN
        0x7b => Some(94),  // KEY_MUHENKAN
        0x7d => Some(124), // KEY_YEN
        0x7e => Some(121), // KEY_KPCOMMA
        _ => None,
    }
}

fn extended_to_evdev(scan: u16) -> Option<u16> {
    match scan {
        0x1c => Some(96),  // KEY_KPENTER
        0x1d => Some(97),  // KEY_RIGHTCTRL
        0x35 => Some(98),  // KEY_KPSLASH
        0x37 => Some(99),  // Print Screen -> KEY_SYSRQ
        0x38 => Some(100), // KEY_RIGHTALT (AltGr)
        0x47 => Some(102), // KEY_HOME
        0x48 => Some(103), // KEY_UP
        0x49 => Some(104), // KEY_PAGEUP
        0x4b => Some(105), // KEY_LEFT
        0x4d => Some(106), // KEY_RIGHT
        0x4f => Some(107), // KEY_END
        0x50 => Some(108), // KEY_DOWN
        0x51 => Some(109), // KEY_PAGEDOWN
        0x52 => Some(110), // KEY_INSERT
        0x53 => Some(111), // KEY_DELETE
        0x5b => Some(125), // KEY_LEFTMETA (left Windows key)
        0x5c => Some(126), // KEY_RIGHTMETA
        0x5d => Some(127), // KEY_COMPOSE (Menu key)
        0x5e => Some(116), // KEY_POWER
        0x5f => Some(142), // KEY_SLEEP
        0x63 => Some(143), // KEY_WAKEUP
        // media and browser keys
        0x10 => Some(165), // KEY_PREVIOUSSONG
        0x19 => Some(163), // KEY_NEXTSONG
        0x20 => Some(113), // KEY_MUTE
        0x21 => Some(140), // KEY_CALC
        0x22 => Some(164), // KEY_PLAYPAUSE
        0x24 => Some(166), // KEY_STOPCD
        0x2e => Some(114), // KEY_VOLUMEDOWN
        0x30 => Some(115), // KEY_VOLUMEUP
        0x32 => Some(172), // KEY_HOMEPAGE
        0x65 => Some(217), // KEY_SEARCH
        0x66 => Some(156), // KEY_BOOKMARKS
        0x67 => Some(173), // KEY_REFRESH
        0x68 => Some(128), // KEY_STOP
        0x69 => Some(159), // KEY_FORWARD
        0x6a => Some(158), // KEY_BACK
        0x6b => Some(157), // KEY_COMPUTER
        0x6c => Some(155), // KEY_MAIL
        0x6d => Some(226), // KEY_MEDIA
        // E0 2A and E0 36 are "fake shifts" Windows adds around arrow keys when NumLock is on.
        // They are not real presses, so they are dropped.
        0x2a | 0x36 => None,
        _ => None,
    }
}

// ---------------- the other way: evdev to a Windows key, for injecting on Windows

/// A key as `SendInput` needs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowsKey {
    /// the physical key by scan code, so the receiver's own layout decides the letter
    Scan { scan: u16, extended: bool },
    /// a key with no usable scan code (Pause), by virtual-key code
    Virtual(u16),
}

/// evdev codes that are never turned into a Windows key, even though the capture side can read
/// them: power, sleep and wake (the same rule as `input-injection`'s `SYSTEM_KEYS`, D-19).
const NEVER_SENT: [u16; 3] = [116, 142, 143];

/// Convert an evdev key code to the Windows key that presses it, or `None` if there is none or
/// it must never be sent. Built from `windows_to_evdev` itself, so the two directions cannot
/// drift apart: whatever the capture side turns into a code, the injection side turns back.
pub fn evdev_to_windows(code: u16) -> Option<WindowsKey> {
    use std::collections::HashMap;
    use std::sync::OnceLock;

    static TABLE: OnceLock<HashMap<u16, WindowsKey>> = OnceLock::new();
    if NEVER_SENT.contains(&code) {
        return None;
    }
    if code == KEY_PAUSE {
        return Some(WindowsKey::Virtual(VK_PAUSE));
    }
    TABLE
        .get_or_init(|| {
            let mut table = HashMap::new();
            // Plain codes first, so a code two keys produce (Print Screen and Alt+SysRq both
            // give KEY_SYSRQ) uses the plain one.
            for extended in [false, true] {
                for scan in 0..=0xffu16 {
                    if let Some(code) = windows_to_evdev(scan, extended, 0) {
                        table
                            .entry(code)
                            .or_insert(WindowsKey::Scan { scan, extended });
                    }
                }
            }
            table
        })
        .get(&code)
        .copied()
}
