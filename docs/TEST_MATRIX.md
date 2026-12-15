# Test matrix

Each cell is `tested` (with date), `failing` or `not yet tried`. A feature is done only when its
cells have run on real machines. Updated 2026-12-15.

Machines: PC = Windows 11 Pro. T490s = Fedora Workstation, GNOME on Wayland (192.168.1.13).
Acer = Ubuntu, GNOME on Wayland (192.168.1.14). Desktop details came from Hamza; not yet re-checked by command.

| Feature | PC -> T490s | PC -> Acer | Notes |
|---|---|---|---|
| Workspace unit tests (`scripts/test-linux.sh`) | tested 2026-12-15, 45/45 | tested 2026-12-15, 45/45 | Fedora 44 kernel 7.3.4; Ubuntu 26.04.1 kernel 7.0.0. Static musl binaries built on the PC |
| Windows capture alone (`capture_print` example) | — | — | PC only: not yet tried by a person (hooks install and remove cleanly, 2026-12-15, run by Claude) |
| Input: mouse movement | not yet tried | not yet tried | |
| Input: keyboard, letters and modifiers | not yet tried | not yet tried | |
| Input: edge crossing and hotkey | not yet tried | not yet tried | |
| Input: expired grant stops input | not yet tried | not yet tried | |
| Pairing and pinned keys | not yet tried | not yet tried | |
| Capability refused by receiver | not yet tried | not yet tried | |
| Clipboard text, manual and auto | not yet tried | not yet tried | |
| File send and folder browse | not yet tried | not yet tried | |
| Manual connect by IP | not yet tried | not yet tried | |

Conditions still to cover: Wi-Fi client isolation, blocked multicast, elevated windows and lock
screen on the PC, keyboard layouts (including Bangla), sleep and resume.
