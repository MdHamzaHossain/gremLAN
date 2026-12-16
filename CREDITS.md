# Credits

gremLAN is original code. These projects shaped it; each idea is listed with where it came from.

## Lan Mouse (GPL-3.0-or-later) - https://github.com/feschber/lan-mouse
- Workspace split by concern (capture, emulation, event, protocol), one backend file per platform.
- `thiserror` error enums per crate with human messages.
- `rustfmt` line width and the CI shape (fmt once, then build/clippy/test per OS).
- Linux evdev key and button codes as the single key format on the wire, converted once by the
  sender (`gremlan-proto`).
- Scroll measured in 120ths of a notch (`gremlan-proto`).
- Low-level keyboard and mouse hooks on a dedicated thread that swallow events while forwarding
  them (`input-capture`, Windows).
- Trust as a list of authorized peer key fingerprints kept by the listening machine, shown to
  people as a fingerprint to compare (`gremlan-trust`). Lan Mouse pins DTLS certificates; we pin
  Noise static keys.
- Capturing on GNOME's Wayland through the InputCapture portal's pointer barriers, with the input
  arriving over libei (`input-capture/src/portal.rs`). Known from Lan Mouse's design, not read from
  its code; the crossing decisions in `input-capture/src/portal_crossing.rs` are our own.

## The Noise Protocol Framework (public domain) - https://noiseprotocol.org/noise.html
- The XX handshake, the prologue to bind our protocol version, and channel binding through the
  handshake hash, which our pairing code is derived from (`gremlan-trust`). Implemented by the
  `snow` crate (Apache-2.0 / MIT, see THIRD_PARTY_LICENSES).

## Deskflow (GPL-2.0, Synergy lineage) - https://github.com/deskflow/deskflow
Ideas only, never code (D-3).
- Parking the cursor at the screen centre while another machine has the input, and reading moves
  as offsets from it (`input-capture`, Windows).

## Mouse Without Borders (MIT, part of Microsoft PowerToys) - https://github.com/microsoft/PowerToys
Idea only, from its documentation, not its code.
- "Easy Mouse": switching machines at the screen edge can be set to need Shift or Ctrl held. We
  let each machine choose any keys for its own edges, or none (`input-capture/src/crossing.rs`,
  `src/settings.rs`).

## CopyQ (GPL-3.0-or-later) - https://copyq.readthedocs.io/en/stable/security.html
Idea only, from its documentation, not its code.
- A copy carrying `Clipboard Viewer Ignore`, `ExcludeClipboardContentFromMonitorProcessing` or
  `CanIncludeInClipboardHistory` = 0 is a password manager's secret: leave it alone. We never send
  such a copy to another machine (`gremlan-clipboard/src/windows.rs`).
- On Linux, `x-kde-passwordManagerHint` = `secret` marks the same thing (KeePassXC, KDE Wallet).
  We treat the mark's presence as secret and never read such a copy
  (`gremlan-clipboard/src/offer.rs`).

## XDG Desktop Portal (specification) - https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Clipboard.html
- The Clipboard portal, attached to a Remote Desktop session, is how a program reaches the
  clipboard on GNOME's Wayland. We call its published interface; the session with no devices is
  our own finding, tested on GNOME 50.6 (`gremlan-clipboard/src/portal.rs`).

## XDG Desktop Portal: InputCapture (specification) - https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.InputCapture.html
- Sessions, zones, pointer barriers, activation and release, and the libei connection the input
  arrives on. GNOME refusing a barrier between two monitors is our own finding, on GNOME 50.6
  (D-89).

## ashpd (MIT) - https://github.com/bilelmoussaoui/ashpd
- The order of calls in its documented InputCapture example (session, libei connection,
  handshake, zones, barriers, enable, activation loop, release), which `input-capture/src/portal.rs`
  follows. We use ashpd and reis as libraries.

## Fonts (SIL Open Font License 1.1), shipped unchanged in `gremlan-app/ui/fonts/`
- B612 and B612 Mono, Copyright 2012 The B612 Project Authors (https://github.com/polarsys/b612).
  Licence: `gremlan-app/ui/fonts/OFL-B612.txt`.
- Big Shoulders Stencil, Copyright 2019 The Big Shoulders Project Authors
  (https://github.com/xotypeco/big_shoulders). Licence: `gremlan-app/ui/fonts/OFL-BigShouldersStencil.txt`.
- Downloaded 2026-12-16 from https://github.com/google/fonts (`ofl/b612`, `ofl/b612mono`,
  `ofl/bigshouldersstencil`).

## Microsoft documentation
- "Cloud Clipboard and Clipboard History Formats" -
  https://learn.microsoft.com/en-us/windows/win32/dataxchg/clipboard-formats: what the three
  registered marks mean and their values (`gremlan-clipboard/src/windows.rs`).
- "Naming Files, Paths, and Namespaces" -
  https://learn.microsoft.com/en-us/windows/win32/fileio/naming-a-file: the characters and device
  names (`CON`, `NUL`, `COM1`...) Windows refuses, and trailing dots and spaces. We refuse them in
  shared-folder names on every system, so any upload can be saved on Windows
  (`gremlan-proto/src/folder.rs`).

## Algorithms
- Howard Hinnant, "chrono-Compatible Low-Level Date Algorithms" -
  https://howardhinnant.github.io/date_algorithms.html: turning days since 1970 into a calendar
  date with 400-year eras starting in March. Written from the explanation for the shared-folder
  log's UTC times (`gremlan-files/src/log.rs`).

## Security research
- "Trojan Source" (Nicholas Boucher and Ross Anderson, 2021, CVE-2021-42574) -
  https://trojansource.codes: Unicode direction overrides can make text display differently from
  what it is. We refuse them, and other invisible layout characters, in device names
  (`gremlan-trust/src/store.rs`).
- "Mark of the Web" and the `Zone.Identifier` stream (Windows attachment manager) -
  https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-fscc/6e3f7352-d11c-4d76-8c39-2516a9df36e8:
  the stream name and `[ZoneTransfer] ZoneId=3` format that browsers write, so Windows warns
  before running a downloaded file. We write it on every file gremLAN downloads on Windows
  (`gremlan-files/src/asker.rs`).

## Platform documentation
- Linux `uinput` (kernel documentation, https://docs.kernel.org/input/uinput.html): creating a
  virtual keyboard and mouse without root (`input-injection/src/uinput.rs`). The choice to block
  Magic SysRq and power keys is our own, after testing on the Fedora laptop.
- systemd-logind `LockedHint` (https://www.freedesktop.org/software/systemd/man/latest/org.freedesktop.login1.html):
  reading whether the session is locked, over D-Bus (`src/desktop.rs`). Unknown counts as locked.
- XDG user directories (`user-dirs.dirs`, https://www.freedesktop.org/wiki/Software/xdg-user-dirs/):
  where the desktop keeps the Downloads folder (`src/config.rs`).
- POSIX `cp`, destination rule: an existing folder gets the file inside, otherwise the path is the
  new name (`src/folder_commands.rs`, D-48).
