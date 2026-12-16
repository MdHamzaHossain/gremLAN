//! Linux injection through `/dev/uinput`: one virtual device that is both a keyboard and a mouse.
//!
//! `uinput` is a kernel feature, so this works the same under GNOME Wayland, KDE and X11: the
//! desktop sees an ordinary input device. Access needs write permission on `/dev/uinput` (on
//! the test laptops, a udev `uaccess` rule for the user at the seat).
//!
//! All decisions are in `Translator`; this file only creates the device and writes. Dropping the
//! device releases every held key and button first, then destroys it.
//!
//! Sources: linux/uinput.h and linux/input.h for the ioctl numbers and structs; the kernel's
//! "uinput module" documentation for the order of setup calls.

use std::ffi::CStr;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

use gremlan_proto::{Event, BUTTON_CODES, KEY_CODES};

use crate::error::InjectionError;
use crate::translate::{
    RawEvent, Translator, EV_KEY, EV_REL, EV_SYN, REL_HWHEEL, REL_HWHEEL_HI_RES, REL_WHEEL,
    REL_WHEEL_HI_RES, REL_X, REL_Y, SYSTEM_KEYS,
};

const DEVICE_PATH: &CStr = c"/dev/uinput";

/// Name shown in `libinput list-devices` and GNOME settings.
pub const DEVICE_NAME: &str = "gremLAN virtual input";

/// `BUS_VIRTUAL` from linux/input.h.
const BUS_VIRTUAL: u16 = 0x06;

// ---------------- ioctl numbers (linux/uinput.h), built as the kernel's _IO and _IOW macros do

const UINPUT_IOCTL_BASE: u32 = b'U' as u32;
const IOC_WRITE: u32 = 1;

const fn io(nr: u32) -> u32 {
    (UINPUT_IOCTL_BASE << 8) | nr
}

const fn iow(nr: u32, size: usize) -> u32 {
    (IOC_WRITE << 30) | ((size as u32) << 16) | (UINPUT_IOCTL_BASE << 8) | nr
}

pub(crate) const UI_DEV_CREATE: u32 = io(1);
pub(crate) const UI_DEV_DESTROY: u32 = io(2);
pub(crate) const UI_DEV_SETUP: u32 = iow(3, std::mem::size_of::<libc::uinput_setup>());
pub(crate) const UI_SET_EVBIT: u32 = iow(100, std::mem::size_of::<libc::c_int>());
pub(crate) const UI_SET_KEYBIT: u32 = iow(101, std::mem::size_of::<libc::c_int>());
pub(crate) const UI_SET_RELBIT: u32 = iow(102, std::mem::size_of::<libc::c_int>());

/// A virtual keyboard and mouse. Events written to it reach the desktop like real input.
pub struct UinputDevice {
    fd: OwnedFd,
    translator: Translator,
}

impl UinputDevice {
    /// Create the device. The desktop needs a moment (about half a second) to pick it up, so
    /// events sent straight away may be lost.
    pub fn create() -> Result<Self, InjectionError> {
        // SAFETY: valid C string, flags are plain constants; the result is checked.
        let raw = unsafe { libc::open(DEVICE_PATH.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC) };
        if raw < 0 {
            return Err(InjectionError::Open(
                std::io::Error::last_os_error().to_string(),
            ));
        }
        // SAFETY: `raw` is a file descriptor we just opened and own.
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };

        set_bit(&fd, UI_SET_EVBIT, EV_SYN)?;
        set_bit(&fd, UI_SET_EVBIT, EV_KEY)?;
        set_bit(&fd, UI_SET_EVBIT, EV_REL)?;
        // System keys are not advertised, so no kernel or desktop handler expects them.
        for key in KEY_CODES.filter(|key| !SYSTEM_KEYS.contains(key)) {
            set_bit(&fd, UI_SET_KEYBIT, key)?;
        }
        for button in BUTTON_CODES {
            set_bit(&fd, UI_SET_KEYBIT, button)?;
        }
        for code in [
            REL_X,
            REL_Y,
            REL_WHEEL,
            REL_HWHEEL,
            REL_WHEEL_HI_RES,
            REL_HWHEEL_HI_RES,
        ] {
            set_bit(&fd, UI_SET_RELBIT, code)?;
        }

        // SAFETY: uinput_setup is plain data; all-zero is a valid value.
        let mut setup: libc::uinput_setup = unsafe { std::mem::zeroed() };
        setup.id.bustype = BUS_VIRTUAL;
        setup.id.version = 1;
        for (slot, byte) in setup.name.iter_mut().zip(DEVICE_NAME.bytes()) {
            *slot = byte as libc::c_char;
        }
        // SAFETY: `setup` lives for the call and matches the size encoded in UI_DEV_SETUP.
        check(
            unsafe { libc::ioctl(fd.as_raw_fd(), UI_DEV_SETUP as libc::Ioctl, &setup) },
            "UI_DEV_SETUP",
        )?;
        // SAFETY: no argument.
        check(
            unsafe { libc::ioctl(fd.as_raw_fd(), UI_DEV_CREATE as libc::Ioctl) },
            "UI_DEV_CREATE",
        )?;

        Ok(Self {
            fd,
            translator: Translator::new(),
        })
    }

    /// Inject one received event.
    pub fn inject(&mut self, event: Event) -> Result<(), InjectionError> {
        let raw = self.translator.translate(event);
        self.write_all(&raw)
    }

    /// Release every held key and button (controller gone, grant expired).
    pub fn release_all(&mut self) -> Result<(), InjectionError> {
        let raw = self.translator.release_all();
        self.write_all(&raw)
    }

    fn write_all(&self, events: &[RawEvent]) -> Result<(), InjectionError> {
        for event in events {
            // SAFETY: input_event is plain data; zeroed time is fine (the kernel stamps it).
            let mut raw: libc::input_event = unsafe { std::mem::zeroed() };
            raw.type_ = event.kind;
            raw.code = event.code;
            raw.value = event.value;
            let size = std::mem::size_of::<libc::input_event>();
            // SAFETY: writes `size` bytes from a live, initialised struct.
            let written = unsafe {
                libc::write(
                    self.fd.as_raw_fd(),
                    (&raw as *const libc::input_event).cast(),
                    size,
                )
            };
            if written != size as isize {
                return Err(InjectionError::Write(
                    std::io::Error::last_os_error().to_string(),
                ));
            }
        }
        Ok(())
    }
}

impl Drop for UinputDevice {
    fn drop(&mut self) {
        // Release first, so nothing stays pressed even for a moment on a desktop that is slow
        // to notice the device going away.
        let _ = self.release_all();
        // SAFETY: no argument; the fd is closed by OwnedFd afterwards.
        unsafe { libc::ioctl(self.fd.as_raw_fd(), UI_DEV_DESTROY as libc::Ioctl) };
    }
}

fn set_bit(fd: &OwnedFd, request: u32, bit: u16) -> Result<(), InjectionError> {
    // SAFETY: these ioctls take an int by value.
    let result = unsafe {
        libc::ioctl(
            fd.as_raw_fd(),
            request as libc::Ioctl,
            libc::c_int::from(bit),
        )
    };
    check(result, "UI_SET_*BIT")
}

fn check(result: libc::c_int, call: &'static str) -> Result<(), InjectionError> {
    if result < 0 {
        return Err(InjectionError::Setup {
            call,
            reason: std::io::Error::last_os_error().to_string(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Known values from linux/uinput.h on x86_64, so a wrong macro or struct size shows up here
    // instead of as a silent EINVAL on a laptop.
    #[test]
    fn ioctl_numbers_match_the_kernel_header() {
        assert_eq!(UI_DEV_CREATE, 0x5501);
        assert_eq!(UI_DEV_DESTROY, 0x5502);
        assert_eq!(UI_DEV_SETUP, 0x405c_5503);
        assert_eq!(UI_SET_EVBIT, 0x4004_5564);
        assert_eq!(UI_SET_KEYBIT, 0x4004_5565);
        assert_eq!(UI_SET_RELBIT, 0x4004_5566);
    }

    #[test]
    fn structs_have_the_kernel_sizes() {
        assert_eq!(std::mem::size_of::<libc::uinput_setup>(), 92);
        assert_eq!(std::mem::size_of::<libc::input_event>(), 24);
    }

    #[test]
    fn device_name_fits_with_its_terminating_zero() {
        assert!(DEVICE_NAME.len() < libc::UINPUT_MAX_NAME_SIZE);
    }
}
