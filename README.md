# gremLAN

**A gremlin in your LAN that moves your cursor, spills your clipboard onto the other laptop and
eats the wrong keystrokes.** One mouse for all your machines is the mischief. The design makes sure
the gremlin only does what you let it.

> This is currently a personal WIP project made with claude

gremLAN makes your own machines act like one workspace: one mouse and keyboard, a shared clipboard,
and a shared folder on each. Letting another machine type on yours lets it run anything there, so
**the machine being controlled checks every permission**, and nothing travels unencrypted.

> **Status: in development.** It works between the author's machines: a Windows PC controlling a
> Fedora and a Kali laptop, one or both at once. Not released yet.

## What works

| What | State |
|---|---|
| A Windows PC controls Linux laptops: mouse, keyboard, several at once | Tested by hand |
| Crossing at the screen edge, switch hotkey, kill switch | Tested by hand |
| Shared clipboard (text), both ways | Tested by hand |
| Shared folder: browse, download, upload, delete | Tested by hand, PC to laptop |
| Pairing with a 6-digit code, separate permissions for each device | Tested by hand |
| A Windows PC controls another Windows machine | Mouse and keyboard tested; clipboard, folder and kill switch not yet |
| A desktop window around the commands (Windows) | Home, Devices and Settings used on the PC; the rest not yet tried with a laptop |
| A Linux machine (GNOME) controls another machine | Built, not yet tried |
| Finding machines on the network by themselves | Built, tried on one PC only |
| Linux desktops other than GNOME | In progress |

Details are in [`docs/FEATURES.md`](docs/FEATURES.md), and what ran on which machine, with dates, in
[`docs/TEST_MATRIX.md`](docs/TEST_MATRIX.md). **497 tests pass on Windows and 480 on Linux** (Ubuntu
under WSL).

## The window

`gremlan-app` is a small desktop window around the terminal commands. It starts and stops
`gremlan control` and types the same lines you would type; it decides nothing itself, so every
rule is still enforced on the receiving machine. Windows only for now.

| Home                                                                                                          | Clipboard                                                                                         |
| ------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------- |
| ![Home: start and stop controlling, the output, a command line](docs/screenshots/window-home.png)             | ![Clipboard: one row for each laptop, and send to all](docs/screenshots/window-clipboard.png) |
| **Folder**                                                                                                    | **Settings**                                                                                      |
| ![Folder: list, download and upload on a chosen laptop, or upload to all](docs/screenshots/window-folder.png) | ![Settings: hotkeys, clipboard mode and the window colours](docs/screenshots/window-settings.png) |

Laptop names in the pictures are stand-ins. Home, Devices and Settings have been used on the PC;
the Pair, Clipboard and Folder screens are built but not yet tried against a laptop
([test matrix](docs/TEST_MATRIX.md)).

## Use it

**1. Once on each Linux machine that will be controlled**, so gremLAN can create its virtual mouse
and keyboard without root:

```sh
echo 'KERNEL=="uinput", SUBSYSTEM=="misc", TAG+="uaccess", OPTIONS+="static_node=uinput"' \
  | sudo tee /etc/udev/rules.d/60-gremlan-uinput.rules
sudo udevadm control --reload && sudo udevadm trigger   # or log out and in
```

**2. Let port 4250 in** on the machine being controlled: TCP for everything, and UDP so that others
can find it.

**3. Pair, once.** Run the first command on one machine and the second on the other:

```sh
gremlan pair --listen
gremlan pair            # pick the machine from a list, or give its address: gremlan pair 192.0.2.11
```

Compare the 6-digit code on both screens. Then each side says what the other may do on it.

**4. Control.**

```sh
gremlan receive                          # on the machine being controlled; it asks before allowing
gremlan control 192.0.2.11 --side right  # on the machine you sit at
```

Move past the right edge of your screen, and you are on the other machine.

| Keys | What they do |
|---|---|
| Ctrl+Alt+Shift+G | switch machine; always brings input back |
| Ctrl+Alt+Shift+H | come straight home |
| Ctrl+Alt+Shift+C | send the clipboard of the machine the pointer is on |
| Ctrl+Alt+Shift+K | **kill switch:** input back, everything disconnected |

**Files:** choose a folder with `gremlan settings share <full path>`. Then type `ls`, `download`,
`upload`, `mkdir` or `delete` where `control` or `receive` is running.

Several laptops at once, every command and every setting: [`docs/COMMANDS.md`](docs/COMMANDS.md).

## Run the tests

```sh
cargo test --workspace                          # Windows
cargo test --workspace --exclude gremlan-app    # Linux
scripts/test-linux.sh user@laptop               # cross-build, then run on a Linux machine over SSH
```

## How it works

```
controller                                            receiver
capture -> edge crossing -> encode  ==Noise==> pinned key? -> decode -> input gate -> type
                                    encrypted  (handshake)              |
                                    TCP 4250                   capability, grant for
                                                               this session, not locked,
                                                               Enter first, rate limit
```

The receiver decides everything about its own input. A changed controller can't skip a check,
because the check doesn't run there.

```
gremlan-proto/       messages to bytes and back, strictly checked
gremlan-trust/       keys, the encrypted channel, permissions, the input gate
input-capture/       reads mouse and keyboard, decides when the pointer crosses
input-injection/     types and moves on the machine being controlled; blocks power keys
gremlan-clipboard/   what may be copied across
gremlan-files/       the shared folder
src/                 the commands, pairing, finding machines, the lock check
gremlan-app/         the desktop window (Tauri), a wrapper around the commands
docs/                commands, features, threat model, test matrix
```

Diagrams: [overview](docs/diagrams/overview.md), [pairing](docs/diagrams/pairing.md), [shared folders](docs/diagrams/shared-folder.md).

## Design decisions

- **Every rule is enforced on the receiving machine**, at the protocol layer, and each one has
  tests that allow, deny, and fail when the rule is deliberately broken.
- **Noise XX with pinned keys** (`snow`): a device is known only by the key its handshake proved,
  and the connecting machine checks the other's key before revealing its own.
- **Pairing alone allows nothing.** Input needs the permission _and_ a yes from the person at the
  other machine for this connection (1 hour by default, 8 hours at most), which ends on disconnect.
- **When unsure, refuse:** a machine that can't tell whether it is locked counts as locked, and a silent
  connection is ended after 15 s with every held key released.
- **Downloads are marked like a browser's** on Windows, so Windows warns before running a
  downloaded program. After you refuse control, that device isn't asked again for a minute.
- **Linux injection through `uinput`**, below the display server, so it doesn't depend on
  the desktop's own APIs (tested on GNOME Wayland only so far).

## Known limitations

**Before you start**

- Not released yet. Build it yourself with `cargo build --release`. Builds are unsigned, so Windows
  SmartScreen warns on first run.
- A device in control can do anything you could at that machine. Allow only your own devices.
- Update all machines together: a build that meets a message it doesn't know closes the connection.
- An administrator or root on a machine can read its device key.

**Controlling**

- With the pointer on another machine, every key goes there, Ctrl+Z and Ctrl+C included. Pressed in the
  terminal running `receive`, they suspend or stop it.
- Windows keeps other programs' input out of administrator windows, the lock screen and permission
  prompts, and nothing can press Ctrl+Alt+Del there.
- Run one `gremlan control` at a time. For several laptops, save a layout.
- Pointer acceleration can make coming back by the edge imprecise. The hotkey always works.

**Linux**

- Only GNOME on Wayland has been tried. Controlling *from* Linux needs GNOME, and handles one machine.
- Desktops that can't say whether the screen is locked (Sway, Hyprland, i3) refuse input until you
  accept the risk: `gremlan settings unknown-lock allow`.
- GNOME 50 asks about the clipboard each time gremLAN starts, whatever its dialog offers.

**Files**

- No old copies are kept: replacing or deleting is final (the log records it).
- If `gremlan control` exits in the middle of a transfer, a hidden `.gremlan-…` file can stay behind. It
  is never listed, and you can delete it.

**Finding machines**

- Some networks block it; typing the address always works. While a machine is pairing or receiving, it
  tells its name to anyone on the network who asks (`gremlan settings discoverable off` stops that).

## Documents

- [`CONTRIBUTING.md`](CONTRIBUTING.md): how to set up, change something, or review a change.
- [`docs/FEATURES.md`](docs/FEATURES.md): everything gremLAN does, and where each feature was
  tried.
- [`docs/COMMANDS.md`](docs/COMMANDS.md): every command, option, key and setting.
- [`docs/THREAT_MODEL.md`](docs/THREAT_MODEL.md): who might lie to a machine, what they'd gain,
  what stops them, and what is built so far.
- [`docs/TEST_MATRIX.md`](docs/TEST_MATRIX.md): every feature on every machine: tested,
  failing or not yet tried, with dates.
- [`docs/STYLE_REFERENCE.md`](docs/STYLE_REFERENCE.md): the conventions taken from Lan Mouse.
- [`CREDITS.md`](CREDITS.md) and [`PROVENANCE.md`](PROVENANCE.md): every idea taken from another
  project, where it came from and where it lives here. No code has been copied.
- [`THIRD_PARTY_LICENSES/`](THIRD_PARTY_LICENSES/): the licence of every dependency.

## Built with

Rust; `snow` (Noise protocol), `windows-sys` (Windows API), `libc` (Linux), `zbus` (D-Bus),
`ashpd` and `reis` (input capture on Linux). The window is Tauri with plain TypeScript, no framework:
the source is `gremlan-app/ui-src/` (its [README](gremlan-app/ui-src/README.md) shows how the files fit
together), and `npm ci && npm run build` in `gremlan-app/` compiles it. The compiled `ui/js/` is
committed, so building the app needs only cargo.
Full list with licences in [`THIRD_PARTY_LICENSES/`](THIRD_PARTY_LICENSES/README.md).

**AI tools used:** Claude Code (Claude Opus and Sonnet) wrote the code; the author made the
decisions and tested it on the machines; Puku and GitHub Copilot reviewed the design and code for security issues (findings
that came with a failing case were fixed, such as the controlling PC being able to renew its
own control); Copilot also gave a second opinion on the threat model; Kiro audited licences,
credits and these claims.

## Author

[MdHamzaHossain](https://github.com/MdHamzaHossain). A personal project, inspired mainly by
[Mouse Without Borders](https://learn.microsoft.com/en-us/windows/powertoys/mouse-without-borders)
(Microsoft PowerToys), the tool that made one mouse across machines feel normal, and by
[Lan Mouse](https://github.com/feschber/lan-mouse).

What was taken from each is listed in [`CREDITS.md`](CREDITS.md) and
[`PROVENANCE.md`](PROVENANCE.md). Short version: from Mouse Without Borders, the idea of edge
switching that needs a held key (from its documentation, not its code); from Lan Mouse, the
workspace layout, evdev key codes on the wire, and how the Windows hooks are used. No code was
copied from either. [Mousehop](https://github.com/jondkinney/mousehop) was studied as a
reference, but nothing was taken from it. Nothing is forked.

Licence: GPL-3.0-or-later.
