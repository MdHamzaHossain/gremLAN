# Changelog

All changes users will notice, newest first. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow semver with
gremLAN's meaning of breaking: a PC and a laptop on different majors can't talk, or saved
pairings or settings must be redone. Before 1.0.0 a minor version may break.

## Unreleased

### Added
- Finding machines without typing an IP address: `gremlan find` lists the ones pairing or
  receiving on this network, `gremlan pair` with no address lets you pick one, and `gremlan
  control <paired name>` finds it. Turn answering off with `gremlan settings discoverable off`.
  Tried only on one Windows PC.

### Security
- Linux: on desktops that can't say whether the screen is locked (Sway, Hyprland, i3), `receive` now
  refuses input instead of assuming it is open. `gremlan settings unknown-lock allow` accepts the risk;
  common lockers are still noticed. KDE, Cinnamon, MATE and XFCE are asked directly. Not yet tried on a
  real desktop other than GNOME.
- A receiving machine no longer presses the wake-up key, as it already refused power and sleep.
- `control` no longer lets another machine write this clipboard while this one is locked.

### Added
- The laptop has its own kill switch: type `kill` in `receive`, or press the kill switch hotkey
  (Ctrl+Alt+Shift+K by default, through the desktop's global shortcuts portal). Every
  connection closes, every key is released, and `receive` stops.
- A home key setting, `gremlan settings home` (Ctrl+Alt+Shift+H by default), for bringing input
  back to the PC in one press once several laptops are controlled. Checked against the other
  shortcuts; with one laptop, `control` already uses it.
- A saved screen layout, `gremlan settings layout`, for several laptops: each one `right`, `left`,
  `above` or `below` the PC or an earlier laptop, optionally shifted along that edge. Saved and
  checked; `gremlan control` with no address uses it.
- `gremlan control` with no address controls every laptop in the saved layout: crossing where
  screens touch (laptop to laptop too), the hotkey cycles, the home key comes back, the kill switch
  disconnects them all, and typed commands take a laptop's name or `all`. The clipboard shortcut
  on the PC sends to every laptop; on a laptop it sends that laptop's to the PC, and in auto mode passes it on.
- A Windows machine can be controlled (`gremlan receive` on Windows), with the kill switch hotkey
  and the lock-screen pause. Input was tried between two Windows machines; its clipboard, shared
  folder and notifications are built but not yet tried between machines.
- A Linux machine (GNOME) can control one other machine: `gremlan control <address>`, with its
  clipboard, by the shortcut too wherever the pointer is. Built, not yet tried.
- A window (`gremlan-app`, Windows first): Devices and Settings, calling the same core as the
  terminal. A `theme` setting (`system`, `light`, `dark`) picks its colours; the terminal ignores it.
- The clipboard shortcut also works on the keyboard of a machine running `receive`: it sends that
  machine's clipboard, like typing `send`. Tested automatically on Windows; not yet tried by hand.
- The window can pair devices (the same code and questions as `gremlan pair`) and record hotkeys by
  pressing them. Tested automatically; not yet tried between machines.

### Changed
- Pairing asks each side what the other may do on it, control included. Before, only the side that
  ran `pair --listen` was asked about control, so two machines couldn't control each other.
- Connecting to a machine on another gremLAN protocol version, which was always refused, now says to
  update both.
- `gremlan control <address>` (one laptop) runs through the same loop as several; it behaves as
  before, and the home key works there too.
- No laptop can be named `pc` or `all` in a layout.

### Removed
- The `get` command and the window's Get button. Send from the other machine, or use `clipboard auto`.

### Fixed
- Controlling from Linux: the other machine no longer disconnects while GNOME's dialog waits, and
  input comes back even if the desktop refuses the request.
- Windows: a device that stops reading no longer holds one of `receive`'s threads for good, and
  an offered folder waits 30 s for an answer as on Linux (it gave up after 15 s).
- A slow disk on the other side no longer breaks a folder download after 2 s.
- A laptop that stops reading (its `receive` suspended, say) no longer freezes `gremlan control`:
  after 5 s its sends fail and it is dropped; the others carry on.
- The window: when Connect on the Pair screen fails at once, the reason stays on the screen; and
  a slow screen no longer covers the tab you opened after it.

## 0.1.0 · 2026-12-16

The first complete version: pairing with pinned keys, a Windows PC controlling Linux laptops
(edge or hotkey, kill switch, timed grants with a code to extend), a shared clipboard, and one
shared folder per machine. Details in [`docs/FEATURES.md`](docs/FEATURES.md).
