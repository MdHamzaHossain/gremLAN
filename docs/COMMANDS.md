# Commands

Every command gremLAN has. The same list is printed by `gremlan` with no arguments. Where each
runs: **Either** means Windows and Linux. "PC" and "laptop" below mean the machine that controls
and the machine being controlled.

## The commands

| Command | Runs on | What it does |
|---|---|---|
| `gremlan pair --listen [--port N] [--name NAME]` | Either | Waits up to 2 minutes for another device to pair. Run this first. |
| `gremlan pair [address] [--port N] [--name NAME]` | Either | Pairs with a device that is listening. Without an address, you pick it from a list. |
| `gremlan receive [--port N] [--screen WxH] [--edge E] [--once]` | Either | Lets paired devices ask for control, and serves the clipboard and shared folder. |
| `gremlan control <address or paired name> [--port N] [--side S] [--edge E] [--hotkey K]` | Either | Controls a paired machine. With no address: every laptop in the saved layout (Windows only). On Linux it needs GNOME. |
| `gremlan find` | Either | Lists machines on this network that are pairing or receiving. |
| `gremlan devices` | Either | Shows this device's key, where its files are, and the paired devices. |
| `gremlan settings ...` | Either | Shows or changes this machine's settings (below). |
| `gremlan --version` | Either | Prints the version. |

The default port is 4250. The machine being controlled must let it in: TCP for everything, UDP to be
found.

### Finding machines

A machine running `pair --listen` or `receive` answers when another looks for it, with its name.
So you can type `gremlan pair` with no address and pick from a list, or `gremlan control
<paired name>`. It needs UDP 4250 let in by that machine's firewall. Some networks block it; the
address always works. `gremlan settings discoverable off` stops this machine answering.

### Pairing

1. On the first device: `gremlan pair --listen`.
2. On the second: `gremlan pair`, and pick the first from the list. If it isn't there, give its
   address: `gremlan pair 192.0.2.11`.
3. Both show the same 6-digit code. Each side must say `y` after comparing the two screens.
4. Each side then answers what the *other* device may do with this one (none of it is allowed
   until you say yes):
   - ask for control of the mouse and keyboard (you are still asked each time it connects);
   - put text into this clipboard;
   - receive this clipboard (a copy marked secret by a password manager is never sent);
   - use this machine's shared folder: `none`, `read` (browse and download) or `modify` (also
     upload, replace and delete).

Pairing again with the same device replaces what it was allowed.

### `receive` (laptop)

| Option | Meaning |
|---|---|
| `--port N` | Listen on a different port. |
| `--screen WxH` | Give the screen size if it can't be found, for example `1920x1080`. |
| `--edge E` | How *this* screen's edge is crossed back to the PC, for this run only (same values as the `edge` setting). |
| `--once` | Stop when the first session ends. |

When a paired PC asks for control, the terminal asks:

```
"PC" asks to control this machine's mouse and keyboard.
Allow? [y = 1 hour / a number of minutes (max 480) / N]
```

- `y` allows an hour; `30` allows 30 minutes; anything else (or just Enter) refuses. After a
  refusal that device isn't asked again for a minute.
- A minute before the grant runs out you get a warning. When it runs out, input comes back to the
  laptop and you may extend it within the **extend window** (30 seconds by default) by typing the
  4-digit code shown (`4821` for an hour, `4821 30` for 30 minutes). You get 3 tries; Enter alone
  says no.
- If *another* device asks while one is controlling, that one's input pauses and you must type
  the code to allow it. The device in control can never ask for more time itself.
- `receive` keeps waiting for the next connection until nobody has been connected for
  `receive-timeout` minutes (30 by default), or Ctrl+C.

### `control` (PC)

On Linux (v2, not yet tried) `control <address>` works with one machine: GNOME asks once to
allow input capture (and the clipboard, if a paired device may use it), the pointer leaves on touch, and while it is at home the desktop's own shortcuts are the kill
switch and the clipboard shortcut. Several laptops need Windows.

| Option | Meaning |
|---|---|
| `--port N` | The laptop's port, if not 4250. |
| `--side right\|left\|top\|bottom` | Where the laptop sits next to the PC's screen (default `right`). |
| `--edge E` | How the PC's screen edge crosses, for this run only. |
| `--hotkey K` | The switch hotkey, for this run only (for example `leftctrl+leftshift+g`). |

Keys while it runs:

| Keys | What happens |
|---|---|
| Move the cursor past the edge on the `--side` | Crosses to the laptop. |
| Ctrl+Alt+Shift+G | Switches between the PC and the laptop. Always brings input back. |
| Ctrl+Alt+Shift+H | Back to the PC at once. |
| Ctrl+Alt+Shift+K | **Kill switch.** Input back at once, the connection closes, `control` exits. The laptop must allow again. |
| Ctrl+Alt+Shift+C | Sends the clipboard of the machine the pointer is on to the other one. |

(Those are the defaults; each can be changed with `settings`.)

### `control` with several laptops (PC)

`gremlan control` with no address connects to every laptop in the saved layout
(`gremlan settings layout`, D-80), one after another; each laptop's user answers in turn. A laptop
that doesn't answer, sits beside one that didn't, or would overlap another screen is left out with
the reason; the rest are controlled. Tested by hand with two laptops (see the test matrix).

| Keys | What happens |
|---|---|
| Move the cursor past an edge | Crosses to the screen touching it there: PC to laptop, laptop to laptop, laptop to PC. An edge nothing touches is a wall. |
| Ctrl+Alt+Shift+G | Next laptop, then back to the PC (D-78). |
| Ctrl+Alt+Shift+H | Back to the PC at once (D-79). |
| Ctrl+Alt+Shift+K | **Kill switch.** Every laptop disconnects; `control` exits. |
| Ctrl+Alt+Shift+C | On the PC: its clipboard to every laptop. On a laptop: that laptop's to the PC; with `clipboard = auto`, also on to every other laptop (D-82). |

Typed commands may start with a layout name or `all`: `laptop-b ls docs`, `all send`,
`all upload report.pdf`. Without one they go to the laptop the pointer is on or was last on
(D-81).

## Typing commands while `control` or `receive` runs

These work on both sides. Type them in the terminal where gremLAN is running.

### Kill switch (laptop)

| Command | What happens |
|---|---|
| `kill` (typed in `receive`, even while a question is waiting) | Closes every connection, releases every key, and stops `receive`. Anyone must ask and be allowed again after you start it. |
| Ctrl+Alt+Shift+K on the laptop (the `killswitch` setting) | The same. It uses the desktop's global shortcuts portal, so GNOME may ask once to allow it; if the desktop has no portal, `receive` says so at start and `kill` is the way. |

### Clipboard

| Command | What happens |
|---|---|
| `send` | Sends this machine's clipboard text to the other one. |
| Ctrl+Alt+Shift+C on the keyboard of a machine running `receive` (the `clipboard-shortcut` setting) | The same as `send`, while gremLAN shares this clipboard with at least one paired device. GNOME may ask once to allow it, together with the kill switch. Not yet tried by hand. |

There is no command to fetch the other machine's clipboard: send it from there, or turn on
`clipboard auto`, which brings a new copy over on crossing.

### The other machine's shared folder

| Command | What happens |
|---|---|
| `ls [path]` | Lists a folder there. |
| `download <path> [folder here]` | Downloads a file or a whole folder into Downloads unless you name a folder. Never overwrites (`name (1)`). |
| `upload [--replace] <file or folder> [there]` | Like `cp`: `there` is a folder to put it in, or its full new path (missing folders are made). Needs *modify*. An existing file is replaced only with `--replace`. |
| `mkdir <path>` | Makes every missing folder on the way. Needs *modify*. |
| `delete <path>` | Deletes a file, or a folder and everything in it. Needs *modify*. |
| `cancel` | Stops the transfer; nothing half-written is kept. |

Paths use `/` or `\`. Quote paths with spaces. Links are never followed or sent.

## Settings

`gremlan settings` shows every setting. They are saved in a plain text file in gremLAN's own
folder (`gremlan devices` prints it); `#` starts a comment. A wrong value is refused, never
guessed.

Keys are physical keys named as in Linux's input codes (`leftctrl`, `a`, `f5`, or `key<n>`).
`ctrl`, `shift`, `alt` and `win` mean the left one. `record` (Windows only) lets you press the
keys and let go.

| Command | Default | What it does |
|---|---|---|
| `settings edge auto\|<keys>\|record` | `auto` | Crossing out of this machine's screen: on touch, or only while the keys are held. |
| `settings hotkey <keys>\|record` | Ctrl+Alt+Shift+G | The switch hotkey. |
| `settings killswitch <keys>\|record` | Ctrl+Alt+Shift+K | The kill switch. It must differ from the hotkey by at least one key each way. |
| `settings layout '<entry>; ...'\|none` | none | Where each laptop's screen sits (D-80): `name@address right\|left\|above\|below [of <earlier name>] [+/-pixels]`, e.g. `laptop-a@192.0.2.11 right; laptop-b@192.0.2.12 right of laptop-a +100`. Used by `control` with no address. |
| `settings home <keys>\|record` | Ctrl+Alt+Shift+H | Back to the PC in one press, for several laptops (D-79). Must differ from the other shortcuts. |
| `settings clipboard manual\|auto` | `manual` | `auto` also shares the clipboard on crossing, only when something new was copied. |
| `settings clipboard-shortcut <keys>\|record` | Ctrl+Alt+Shift+C | Sends the clipboard of the machine the pointer is on; in `receive`, this machine's. |
| `settings clipboard-ignore <a.exe, b.exe>` | KeePass, KeePassXC, 1Password, Bitwarden | Programs whose copies never leave this machine. |
| `settings share <full folder path>\|none` | `none` | The one folder paired devices may use, as each was allowed at pairing. |
| `settings extend-window <seconds>\|off` | 30 | Laptop: how long you have to extend control after it runs out (at most 300; `off`: it just ends). |
| `settings discoverable on\|off` | on | Whether `find` on other machines sees this one, while it is pairing or receiving. |
| `settings unknown-lock refuse\|allow` | refuse | Linux desktops that can't say whether the screen is locked (Sway, Hyprland, i3): refuse input and clipboard there, or accept that a locked screen may be missed. |
| `settings notifications on\|off` | `on` | Laptop: desktop notifications. The terminal lines stay either way. |
| `settings receive-timeout <minutes>\|0` | 30 | Laptop: `receive` stops after this long with nobody connected (at most a week; `0` or `never`: no limit). |

`discoverable`, `extend-window`, `notifications`, `receive-timeout`, `share` and `unknown-lock` take effect the next time
`receive` (or `control`) starts.

## Setting up a laptop, once

So gremLAN can create its virtual mouse and keyboard without root:

```sh
echo 'KERNEL=="uinput", SUBSYSTEM=="misc", TAG+="uaccess", OPTIONS+="static_node=uinput"' \
  | sudo tee /etc/udev/rules.d/60-gremlan-uinput.rules
sudo udevadm control --reload && sudo udevadm trigger   # or log out and in
```

## Developer commands

| Command | What it shows |
|---|---|
| `cargo test --workspace` | Every test that runs on this OS. |
| `scripts/test-linux.sh user@laptop` | Cross-builds and runs the tests on a Linux machine over SSH (it replaces `~/gremlan-test` there). |
| `scripts/release.sh` | Builds both binaries into `dist/` with `SHA256SUMS`. Signs and uploads nothing. |
| `cargo run -p input-capture --example capture_print -- 30` | Windows: prints captured input for 30 s, then gives it back. |
| `cargo build -p input-injection --example inject_demo --target x86_64-unknown-linux-musl` | Linux: a virtual mouse that traces a small square (needs access to `/dev/uinput`). |
| `cargo build --example desktop_probe --target x86_64-unknown-linux-musl` | Linux: reads the lock state and shows a test notification. |
| `cargo build --example lock_probe --target x86_64-unknown-linux-musl` | Linux: prints whether gremLAN would take this screen as locked. |
