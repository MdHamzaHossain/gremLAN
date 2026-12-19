# Features

What gremLAN does, what protects it, and where each feature has been tried. One machine controls
others, and they share a clipboard and a folder. Every command is in
[`COMMANDS.md`](COMMANDS.md). Every claim here has a test or a cell in
[`TEST_MATRIX.md`](TEST_MATRIX.md); the rules that protect you are in
[`THREAT_MODEL.md`](THREAT_MODEL.md).

**Tested on:** a Windows 11 PC, a Fedora laptop (GNOME on Wayland) and a Kali laptop
(GNOME on Wayland). Where the matrix shows only the Fedora laptop, Kali is assumed to behave the
same, since it runs the same code (D-66). Wherever a feature says *tested*, the date and
the machine are in the matrix.

## Safety, first

- **The receiving machine enforces every rule**, at the protocol layer. A changed controller
  can't skip a check, because the check doesn't run there.
- **Nothing travels unencrypted.** Noise XX with pinned device keys: a device is known only by the
  key its handshake proved, and the connecting machine checks the other's key before revealing its own.
- **Pairing alone allows nothing.** Input needs the permission *and* a grant from the receiving
  user for this connection.
- **Fail closed.** If the receiver can't tell whether it is locked, it counts as locked. A silent
  connection is ended after 15 seconds and every held key is released.
- **Each rule is tested to allow, to deny, and to fail when deliberately broken.**

## Pairing and trust

| Feature | Notes |
|---|---|
| Pairing by a 6-digit code compared on both screens | Both sides must say yes. Tested PC <-> Fedora. |
| Pinned device keys | Unknown keys are refused before any message is read. |
| Separate permissions per device | Input; clipboard in; clipboard out; shared folder (none, read or modify). Changed by pairing again. |
| Find machines on the network | `gremlan find`; pick one to pair with, or control a paired one by name. Tried only on one Windows PC; not between machines. |
| Connect by IP address | Always works, also where the network blocks finding. |

## Mouse and keyboard

"PC" is the machine you sit at, "laptop" the one it controls.

| Feature | Notes |
|---|---|
| Control a Linux laptop's mouse and keyboard | Windows low-level hooks on the PC; a `uinput` virtual device on the laptop, so it works on X11 and Wayland alike. Tested PC -> Fedora. |
| Cross by the screen edge | `--side` says where the laptop sits. Tested. |
| Switch hotkey (Ctrl+Alt+Shift+G) | Always brings input back to the PC. Tested. |
| Edge crossing only while chosen keys are held | `settings edge <keys>`; each machine chooses its own edges. Tested on the Fedora laptop. |
| Kill switch (Ctrl+Alt+Shift+K) | Input back at once, connection closed, the laptop must allow again. Tested. |
| Back here at once (Ctrl+Alt+Shift+H) | Input back to the PC in one press, from any laptop (D-79). Tested. |
| Several laptops at once | A saved layout (`settings layout`) says where each screen sits; `gremlan control` with no address controls them all. The pointer crosses wherever screens touch, laptop to laptop through the PC; an edge nothing touches is a wall. The hotkey cycles PC, each laptop, PC. A laptop that doesn't answer, or sits beside one that didn't, is left out with the reason. Tested PC -> Fedora -> Kali. |
| The PC's kill switch with several laptops | Every laptop disconnects; each keeps receiving. Tested. |
| A laptop that stops reading | (its `receive` suspended, or the machine hung) is dropped after 5 s; the others carry on. Automated test. |
| Kill switch on the laptop | `kill` in `receive`, or the same hotkey on the laptop: everyone disconnected, keys released, receiving stops. Automated tests only so far; not yet tried by hand. |
| A time-limited grant | You choose, per connection: an hour, or 1 to 480 minutes. It ends on disconnect. |
| A minute's warning, then an extension | When the grant runs out, input comes back to the laptop; within the extend window (30 s) you may extend by typing a fresh 4-digit code. No answer ends control. Tested PC -> Fedora. |
| The controlling PC can't renew itself | It is never asked about again while it holds the grant; another device asking while one controls pauses the first one's input and needs the code. Unit-tested (D-61). |
| "Controlled by `<device>`" | A desktop notification plus a terminal line (`settings notifications off` removes only the notification). Tested. |
| Locked laptop: nothing injected | And the PC takes input back at once and says so. Tested on the Fedora laptop and Kali. |
| Locked PC: nothing crosses | The PC's lock screen still feeds the mouse hook, so gremLAN checks the session every 200 ms. Tested; a UAC prompt captures nothing. |
| A refusal pauses asking | After you say no, that device isn't asked again for a minute. |
| A desktop that can't say whether it is locked | Counts as locked, so input is refused (Sway, Hyprland, i3), unless that machine's user sets `unknown-lock allow`; common lockers are then still noticed. KDE, Cinnamon, MATE and XFCE are asked directly. Automated tests only; not yet tried on those desktops. |
| Dangerous keys blocked | Magic SysRq, power, sleep, wake and radio keys are never injected. |

## Clipboard

| Feature | Notes |
|---|---|
| Text, both ways | Shortcut (Ctrl+Alt+Shift+C) on the PC, or `send` in either terminal. Tested PC <-> Fedora. The same shortcut on the laptop's own keyboard sends its clipboard; not yet tried by hand. |
| Automatic mode | `settings clipboard auto`: shares on crossing, only when something new was copied. Tested. |
| Secrets stay put | A copy marked secret by a password manager is never sent, and a per-app ignore list covers the rest (`clipboard-ignore`). Tested on the PC and with KeePassXC on the laptop. |
| With several laptops (D-82) | The shortcut on the PC sends its clipboard to every laptop; on a laptop it brings that laptop's to the PC, and in automatic mode passes it on to the others. `all send` sends to each. Each laptop still checks its own permission. `all send` tested by hand. |
| Size cap | A very large clipboard is refused, not truncated. |
| A permission per direction | Set at pairing. On GNOME the laptop asks permission each time `receive` starts. |

## Shared folder

One shared folder per machine, chosen with `settings share`. Everything is checked by the machine
that owns the folder.

| Feature | Notes |
|---|---|
| Browse and download | `ls`, `download`: a file or a whole folder, never overwriting. Tested PC -> Fedora (about 11 MB/s). |
| Upload, replace, make folders, delete | `upload`, `upload --replace`, `mkdir`, `delete`; need *modify*. Tested. |
| Names and paths | Bangla and emoji names, the longest names and paths, and nested new folders all tested. |
| Cancel | `cancel` stops a transfer and keeps nothing half-written. Tested. |
| With several laptops (D-81, D-82) | Start a command with a laptop's name or `all`: `laptop-a ls`, `all upload report.pdf`. Without one it goes to the laptop the pointer is on or was last on. `laptop-a ls` tested by hand; `all` with folder commands not yet tried. |
| A change log | Changes are logged with version numbers. |
| Refused cleanly | A device with no folder access, or read only, is refused. Tested. |
| Links are never followed or sent | Downloads are marked like a browser's on Windows, so Windows warns before running a downloaded program. |

## Running it

| Feature | Notes |
|---|---|
| `receive` stops by itself | After `receive-timeout` minutes with nobody connected (30; 0 never), or with `--once` when the first session ends. Tested on the Fedora laptop. |
| Several laptops waiting | Two laptops can both be `receive`-ing; one `gremlan control` with a saved layout controls both at once. Tested by hand. |
| Settings you can change | `settings` shows and edits them; a wrong value is refused, never guessed. |
| Release builds | `scripts/release.sh`: a Windows exe (about 1 MB) and a static Linux binary (about 3.3 MB) with `SHA256SUMS`. Unsigned. |

## v2 so far

| Feature | Notes |
|---|---|
| The PC controls a Windows machine (`gremlan receive` on Windows) | Pointer, clicks, scroll, typing and special keys: tested PC -> Windows, 2026-12-16. Its clipboard, its shared folder and the "Controlled by" notification use the same rules as on Linux; built, not yet tried between machines. Windows blocks input into administrator windows, the lock screen and permission prompts. The kill switch and the lock pause are not yet tried |
| A Linux laptop controls one other machine (`gremlan control <address>`) | Through GNOME's input-capture portal: GNOME asks to allow it, and asks again for the clipboard if a paired device may use it. The pointer leaves on touch (held keys apply only on Windows), and the kill switch and clipboard shortcut are the desktop's own while the pointer is at home. Several laptops need Windows. Not yet tried |
| The desktop window (`gremlan-app`, Windows) | Runs `gremlan control` as a child process and types the terminal's own lines into it, so it decides nothing (D-84). Home: start, stop, the output, a command line. Pair: the same code and questions as `gremlan pair`. Clipboard: send to each laptop, or to all. Folder: list, download, upload, upload to all. Devices: paired devices and what each may do. Settings: simple or everything, the theme, and hotkeys recorded by pressing them. Home, Devices and Settings tried on the PC; Pair, Clipboard, Folder and recording not yet |

## Not included

- macOS, phones, screen sharing and chat.
- Two `gremlan control` at once on one PC (both would grab the mouse).
- Old copies: the shared folder keeps none (replacing or deleting is final, and the log
  records it).

See the README's known limitations for the rest.
