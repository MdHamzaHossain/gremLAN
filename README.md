# gremLAN

**A gremlin in your LAN that moves your cursor, spills your clipboard onto the other laptop and
eats the wrong keystrokes.** One mouse for all your machines is the mischief; in v1 that means a
Windows PC controlling one Linux laptop at a time. The design makes sure the gremlin only does
what you let it.

> This is currently a personal WIP project made with claude

gremLAN makes your own machines act like one workspace: one mouse and keyboard across a Windows
PC and Linux laptops, then a shared clipboard and files. It is built secure by design, because
letting another machine type on yours is remote code execution: every permission is checked on
the machine being controlled, and nothing travels unencrypted.

> **Status: in development, working between the author's machines.** A Windows PC controls a
> Fedora laptop or a Kali laptop (one at a time), and they share a clipboard and a folder each.
> v2 work: the PC also controls a Windows machine (tried: mouse and keyboard), a desktop window wraps
> the terminal commands, and Linux controlling other machines is built but not yet tried.
> Not released yet. What has run on which machine is in
> [`docs/TEST_MATRIX.md`](docs/TEST_MATRIX.md).

**486 tests pass on Windows and 469 on Linux** (Ubuntu under WSL; the laptops last ran the v1 suite),
and every security rule has been broken on purpose once to see a test fail.

## Features

| Feature (v1)                                                                                                                                                                                                                                                                                                                          | State                                                                                                                                                                                                                                                                                 |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| (v2) The PC controls a Windows machine: pointer, clicks, scroll, typing, its clipboard and shared folder, and "Controlled by" notifications there | Built; mouse and keyboard tested PC -> Windows, 2026-12-16; clipboard, folder and notifications not yet tried between machines |
| (v2) A Linux laptop controls one other machine, clipboard included (`gremlan control <address>`, GNOME's input-capture portal) | Built; not yet tried |
| (v2) A desktop window (`gremlan-app`): Home starts and stops `gremlan control`; Devices, Pair, Clipboard (per laptop and to all), Folder (list, download, upload) and Settings (with hotkey recording). It decides nothing itself | Built; Home, Devices and Settings tried on the PC; Pair, Clipboard, Folder and recording not yet tried |
| Windows PC controls a Linux laptop's mouse and keyboard over the network (GNOME, Wayland)                                                                                                                                                                                                                                             | Built; tested PC -> Fedora; on Kali by a self-test and by crossing to it while locked                                                                                                                                                                                                 |
| Cross by the screen edge, or with a hotkey (Ctrl+Alt+Shift+G) that always brings input back                                                                                                                                                                                                                                           | Built; tested PC -> Fedora (cross, return by edge, cross again, hotkey)                                                                                                                                                                                                               |
| Kill switch (Ctrl+Alt+Shift+K): input back at once, connection closed, the laptop must allow again                                                                                                                                                                                                                                    | Built; tested PC -> Fedora                                                                                                                                                                                                                                                            |
| The laptop has a kill switch too (D-73): type `kill` in `receive`, or press the hotkey; every connection closes, every key is released, `receive` stops                                                                                                                                                                               | Built; automated tests on the PC, Fedora and Kali; the hotkey and `kill` not yet tried by hand                                                                                                                                                                                        |
| Several laptops at once (D-78): place them in a saved layout (`gremlan settings layout`); the pointer crosses wherever screens touch, laptop to laptop too (through the PC); the hotkey cycles through them, Ctrl+Alt+Shift+H comes straight home, the kill switch disconnects them all; typed commands take a laptop's name or `all` | Built; tested by hand PC -> Fedora -> Kali (edges, cycle, home, `ls`, `all send`, kill switch)                                                                                                                                                                                 |
| Each machine chooses its own edges: cross on touch, or only while chosen keys are held; hotkey changeable (`gremlan settings`)                                                                                                                                                                                                        | Built, unit-tested; not yet run between machines                                                                                                                                                                                                                                      |
| Pairing by a 6-digit code compared on both screens; device keys pinned                                                                                                                                                                                                                                                                | Built; tested PC <-> Fedora                                                                                                                                                                                                                                                           |
| Per-device permissions (input, clipboard each way, shared folder read or modify, each separate) and a time-limited input grant                                                                                                                                                                                                        | Built, tested                                                                                                                                                                                                                                                                         |
| A minute's warning before the grant runs out; then input comes back to the laptop, and its user may extend control within 30 s by typing a 4-digit code shown on the laptop (`extend-window`). The controlling PC can't ask for more time itself, and another device asking while one controls needs the code too (3 tries)           | Built; extending and running out tested PC -> Fedora; the 4-digit code and the rules for asking while in control are unit-tested, not yet run between machines                                                                                                                        |
| "Controlled by <device>" shown on the laptop; no input while it is locked, and the PC takes input back when it is                                                                                                                                                                                                                     | Built; nothing injected while locked tested on the Fedora laptop (by hand); the take-back (D-55) tested on Kali and the Fedora laptop                                                                                                                                                 |
| Shared clipboard (text, manual hotkey, automatic opt-in that sends only a new copy)                                                                                                                                                                                                                                                   | Works PC <-> laptop (shortcut both ways, `send`, auto mode; a secret-marked copy refused on the PC). On GNOME the laptop asks permission each time `receive` starts                                                                                                             |
| One shared folder per machine: browse, download, and (with modify) upload, replace, make folders, delete; changes logged with version numbers                                                                                                                                                                                         | Built; list, download, upload (to a new nested path too), replace, nested folders, delete, cancel, whole folders, Bangla and emoji names, the longest names and paths, and refusal without access tested PC -> Fedora (about 11 MB/s); the laptop using the PC's folder not yet tried |
| Connect by name or IP address (`gremlan find`; not yet tried between machines)                                                                                                                                                                                                                                                            | Built; every real run used it, PC -> Fedora                                                                                                                                                                                                                                           |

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

On each Linux laptop, once, so gremLAN can create its virtual mouse and keyboard without root:

```sh
echo 'KERNEL=="uinput", SUBSYSTEM=="misc", TAG+="uaccess", OPTIONS+="static_node=uinput"' \
  | sudo tee /etc/udev/rules.d/60-gremlan-uinput.rules
sudo udevadm control --reload && sudo udevadm trigger   # or log out and in
```

Then:

| Where  | Command                                                                                      | What happens                                                                                                                                                                                                                                                                                                                       |
| ------ | -------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Laptop | `gremlan pair --listen`                                                                      | waits 2 minutes for the PC; asks you to compare a 6-digit code                                                                                                                                                                                                                              |
| PC     | `gremlan pair <laptop-ip>`                                                                   | shows the same code; both sides must say yes, then each is asked what the other may do on it                                                                                                                                                                                                                                                                                       |
| Laptop | `gremlan receive`                                                                            | waits for the PC; asks "allow?" each time it connects (1 hour by default). If another device already controls the laptop, you type a code instead. Keeps waiting for the next connection after control ends, until 30 minutes pass with nobody connected (`receive-timeout`) or Ctrl+C; `--once` stops when the first session ends |
| PC     | `gremlan control <laptop-ip> --side right`                                                   | move past the right edge to cross; Ctrl+Alt+Shift+G comes back; Ctrl+Alt+Shift+K ends control and disconnects                                                                                                                                                                                                                      |
| PC     | `gremlan settings layout 'laptop-a@192.0.2.11 right; laptop-b@192.0.2.12 right of laptop-a'` | where each laptop's screen sits, for controlling several (`right`, `left`, `above`, `below`, optionally `of` an earlier laptop and `+/-pixels` along the edge)                                                                                                                                                                     |
| PC     | `gremlan control`                                                                            | with no address: asks every laptop in the layout in turn, then controls all that allowed; Ctrl+Alt+Shift+G goes to the next one, Ctrl+Alt+Shift+H comes home                                                                                                                                                                       |
| Either | `gremlan devices`                                                                            | this device's key and the paired devices                                                                                                                                                                                                                                                                                           |
| Either | `gremlan settings`                                                                           | this machine's settings: `edge` (how its own screen's edges cross) and `hotkey`                                                                                                                                                                                                                                                    |
| Either | `gremlan settings edge leftctrl`                                                             | cross out of this machine's screen only while left Ctrl is held (`auto`: on touch, the default)                                                                                                                                                                                                                                    |
| PC     | `gremlan settings hotkey record`                                                             | press the new switch hotkey and let go (recording is Windows only; on Linux type keys like `leftctrl+leftshift`)                                                                                                                                                                                                                   |
| PC     | `gremlan settings killswitch record`                                                         | the same for the kill switch; it must differ from the hotkey by at least one key each way                                                                                                                                                                                                                                          |
| Either | `gremlan settings clipboard auto`                                                            | also share the clipboard on crossing, only when something new was copied (`manual`: only by the shortcut or `send`)                                                                                                                                                                                                                  |
| Either | `gremlan settings share <full path>`                                                         | the one folder paired devices may use, as each was allowed at pairing (`none` to stop)                                                                                                                                                                                                                                             |
| Laptop | `gremlan settings notifications off`                                                         | no desktop notifications; the terminal still says who controls this machine                                                                                                                                                                                                                                                        |
| Laptop | `gremlan settings extend-window 30`                                                          | seconds you have to extend control after it runs out (`off`: it just ends)                                                                                                                                                                                                                                                         |
| Laptop | `gremlan settings receive-timeout 30`                                                        | minutes `receive` waits with nobody connected before it stops (`0`: never; tested with `--once` on the Fedora laptop)                                                                                                                                                                                                              |

`--edge` and `--hotkey` on `control` (and `--edge` on `receive`) change a setting for one run.

While `control` or `receive` runs, type these to use the **other** machine's shared folder:

| Command                                       | What happens                                                                                           |
| --------------------------------------------- | ------------------------------------------------------------------------------------------------------ |
| `ls [path]`                                   | list a folder there                                                                                    |
| `download <path> [folder here]`               | a file or a whole folder, into Downloads unless you name a folder; never overwrites (`name (1)`)       |
| `upload [--replace] <file or folder> [there]` | like `cp`: `there` is a folder to put it in, or its full new path (missing folders made); needs modify |
| `mkdir <path>`                                | makes every missing folder on the way; needs modify                                                    |
| `delete <path>`                               | a file, or a folder and everything in it; needs modify                                                 |
| `cancel`                                      | stops the transfer; nothing half-written is kept                                                       |

Paths use `/` or `\`; quote them if they have spaces. Links are never followed or sent.

Port 4250 (TCP) must be reachable on the laptop.

## Run the tests

The test suites:

```sh
cargo test --workspace                                      # everything that runs on this OS
scripts/test-linux.sh user@laptop                           # cross-build, run on a Linux machine over SSH
```

| Command                                                                                   | What it shows                                                                     |
| ----------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------- |
| `cargo run -p input-capture --example capture_print -- 30`                                | Windows: prints captured input for 30 s, then gives it back                       |
| `cargo build -p input-injection --example inject_demo --target x86_64-unknown-linux-musl` | Linux: a virtual mouse that traces a small square (needs access to `/dev/uinput`) |
| `cargo build --example desktop_probe --target x86_64-unknown-linux-musl`                  | Linux: reads the lock state and shows a test notification                         |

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
gremlan-proto/     the wire format: input events and control messages, strictly validated
input-capture/     Windows: low-level hooks; Linux: the input-capture portal (libei); edge crossing (one laptop, or a layout of several), hotkeys, key ownership
input-injection/   Linux: a uinput virtual device; Windows: SendInput; blocks Magic SysRq and power keys
gremlan-trust/     Noise channel, device keys, paired-device list, the input gate, private files
gremlan-clipboard/ clipboard rules, Windows clipboard, Linux clipboard portal
gremlan-files/     the shared folder: serving it, using another machine's, the change log
gremlan-app/       the desktop window (Tauri), a wrapper around the terminal commands
src/               pairing, the receiver, the controller, GNOME lock state (D-Bus)
docs/              threat model, test matrix, style reference
```

Diagrams: [overview](docs/diagrams/overview.md), [pairing](docs/diagrams/pairing.md), [shared folders](docs/diagrams/shared-folder.md).

## Design decisions

- **Every rule is enforced on the receiving machine**, at the protocol layer, and each one has
  tests that allow, deny, and fail when the rule is deliberately broken.
- **Noise XX with pinned keys** (`snow`): a device is known only by the key its handshake proved,
  and the PC checks the laptop's key before revealing its own.
- **Pairing alone allows nothing.** Input needs the capability _and_ a grant from the laptop's
  user for this connection (1 hour by default, 8 hours at most), which ends on disconnect.
- **Fail closed:** if the laptop can't tell whether it is locked, it counts as locked; a silent
  connection is ended after 15 s and every held key is released.
- **Downloads are marked like a browser's** on Windows, so Windows warns before running a
  downloaded program. After you refuse control, that device isn't asked again for a minute.
- **Linux injection through `uinput`**, below the display server, so it doesn't depend on
  the desktop's own APIs (tested on GNOME Wayland only so far).

## Known limitations

- Not released yet. Builds will be unsigned, so Windows SmartScreen warns on first run ("More
  info", then "Run anyway"); each release comes with `SHA256SUMS` to check the download
  (`sha256sum -c SHA256SUMS`). Or build it yourself: `cargo build --release`
  (`scripts/release.sh` builds both and writes the checksums).
- On GNOME 50 the clipboard permission is asked again each time gremLAN starts: the desktop doesn't
  keep it, whatever the dialog offers.
- The shared folder keeps no old copies: replacing or deleting is final (the log records it).
- If `gremlan control` exits mid-transfer (kill switch, grant ended), a hidden `.gremlan-…`
  temporary file can stay behind; it is never listed and can be deleted.
- One machine controls at a time, and the controlled ones don't talk to each other: a clipboard or
  file goes from one laptop to the other through the machine in control.
- Controlling a Windows machine: Windows keeps other programs' input out of administrator windows,
  the lock screen and permission prompts, and nothing can press Ctrl+Alt+Del there.
- Controlling from Linux needs GNOME with the input-capture portal, works with one machine at a
  time, and crosses on touch only; while the pointer is at home only the kill switch and clipboard
  hotkeys work.
- Two `gremlan control` at once on the same PC is untested and both would grab the mouse; for
  several laptops, use one `gremlan control` with a saved layout. Each laptop is asked in turn
  when it starts.
- With the pointer on a laptop, every key goes there, Ctrl+Z and Ctrl+C included: pressed in the
  terminal running `receive`, they suspend or stop it. The PC then drops that laptop (a send that
  can't go through fails after 5 s) and keeps the others.
- Update the PC and the laptops together: a build that doesn't know a newer message closes the
  connection rather than guess, and says to update both.
- A device in control can do anything you could at the laptop, including start a program that
  answers gremLAN's questions for it. Allow control only to your own devices.
- GNOME's pointer acceleration can make the edge-return estimate drift; the hotkey always works.
- An administrator or root on either machine can read the device key.
- Tested so far on one Windows 11 PC, a Fedora 44 laptop and a Kali laptop (both GNOME). An
  Ubuntu 26.04 laptop ran the earlier tests until it left the test set.

## Documents

- `gremlan find` lists machines on your network, so you don't have to type addresses ([how](docs/COMMANDS.md#finding-machines)).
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

**AI tools used:** Claude Code (Claude Opus and Sonnet) wrote the code with the author directing and
reviewing; Puku and GitHub Copilot reviewed the design and code for security issues (findings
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
