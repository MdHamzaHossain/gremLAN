# Test matrix

Each cell is `tested` (with date), `failing` or `not yet tried`. A feature is done only when its
cells have run on real machines. Updated 2026-12-20.

Machines: PC = Windows 11 Pro. Fedora = a laptop with Fedora Workstation, GNOME on Wayland.
Ubuntu = a second laptop with Ubuntu, GNOME on Wayland. Desktop details were reported by hand; not yet re-checked by command.
**The Ubuntu laptop left the test set on 2026-12-15** and was reinstalled. Its Ubuntu cells keep their
results up to that date and won't be run again.
**Kali = the same second laptop, now Kali Linux with GNOME.** It joined on 2026-12-16
(D-56). Checked by command 2026-12-16: GNOME session on Wayland, kernel 7.1.5. `/dev/uinput`
was root-only until the maintainer's uaccess rule and a reboot (then `user:<user>:rw`). Shared-folder
rows on Kali are covered only by the automated suite (352/352, real files on Kali's disk); the maintainer
chose not to repeat them by hand, as the code is the same as on the Fedora laptop.

**Kali rule (D-66):** where a feature was tested on the Fedora laptop, Kali is assumed to behave
the same, since both run the same code. A Kali cell stays "not yet tried" until it runs there;
the docs (`FEATURES.md`) just don't repeat the gap.

| Feature | PC -> Fedora | PC -> Ubuntu (until 2026-12-15) | PC -> Kali | Notes |
|---|---|---|---|---|
| Workspace unit tests (`scripts/test-linux.sh`) | tested 2026-12-15, 216/216 (after `0898756`) | tested 2026-12-15, 194/194 | tested 2026-12-16, 352/352 (after `0557278`) | Fedora 44 kernel 7.3.4; Ubuntu 26.04.1 kernel 7.0.0. Static musl binaries built on the PC Kali Rolling kernel 7.1.5 (zsh login shell: script fixed for it). |
| uinput device created and classified (`inject_demo`) | tested 2026-12-15: ID_INPUT_MOUSE + KEYBOARD, removed on exit | tested 2026-12-15: same | not yet tried | before the fix both showed a `js0` joystick handler |
| uinput cursor visibly moves (`inject_demo`) | tested 2026-12-15: square traced, seen on the screen | not yet confirmed by a person | not yet tried | run over SSH; needs someone watching the screen |
| Windows capture alone (`capture_print` example) | — | — | — | PC only: not yet tried by a person (hooks install and remove cleanly, 2026-12-15, run by Claude) |
| Lock state read through logind `LockedHint` (zbus probe, static musl, over SSH) | tested 2026-12-15: false unlocked, true while locked | tested 2026-12-15: false unlocked; locked not yet tried | tested 2026-12-16: gremLAN saw the lock (D-55 take-back worked); loginctl showed LockedHint yes/no | Reads the user's display session, so it works from SSH too |
| Desktop notification from gremLAN (`desktop_probe`) | tested 2026-12-15: seen on the screen | not yet tried | not yet tried | |
| Clipboard: `send` on the laptop with an empty clipboard says it is empty (D-59) | tested 2026-12-16 (by hand) | — | not yet tried | |
| `receive` stops by itself: after `receive-timeout` minutes with nobody connected, or `--once` when the session ends (D-62) | tested 2026-12-16 (by hand): `receive-timeout 1` stopped it; `--once` stopped it when the session ended | — | not yet tried by hand (automated suite 385/385, real sockets) | try `gremlan settings receive-timeout 1`, wait a minute; and `receive --once`, control, kill switch |
| `notifications off`: no desktop notifications, the terminal lines stay (D-59) | tested 2026-12-16 (by hand) | — | not yet tried | |
| PC lock screen / UAC not captured (cross, Win+L, type; `capture_print` must print nothing) | — | — | — | PC only. Lock screen **failing 2026-12-16** (by hand): no key captured (password included), but mouse moves were, and it crossed twice while locked (D-64). Fixed (D-65: no crossing while locked); re-tested 2026-12-16: nothing printed while locked (by hand). Unlocked baseline normal. UAC tested 2026-12-16: nothing printed while the prompt was up (by hand) |
| Input: mouse movement | tested 2026-12-15: worked (by hand) | not yet tried | tested 2026-12-16: worked (by hand) | first real run, `gremlan control` -> `gremlan receive` |
| Input: keyboard, letters and modifiers | tested 2026-12-15: worked (by hand; which keys not noted) | not yet tried | tested 2026-12-16: typing worked (by hand) | layouts not checked |
| Input: edge crossing and hotkey | tested 2026-12-15 (after `ff4aab2`): cross, return by edge, cross again; hotkey returns input and keeps the connection (by hand) | not yet tried | tested 2026-12-16: crossing and Ctrl+Alt+Shift+G back (by hand) | first run: return ended the session, fixed in `ff4aab2` |
| Input: kill switch (Ctrl+Alt+Shift+K) ends control and disconnects | tested 2026-12-15 (`0898756`): control ends, `gremlan control` exits, reconnecting asks "allow?" again (by hand) | — | tested 2026-12-16: ended control and disconnected (by hand) | pressing it with the pointer on the PC not separately noted |
| Several laptops from a saved layout: edges between screens, cycle and home keys, kill switch disconnects all, `all send` / `laptop-b ls` (D-78 to D-82) | tested 2026-12-16 (by hand, with the Kali laptop): PC → Fedora → Kali and back by edges, G cycled in order, H came home, `laptop-a ls`, `laptop-b get`, `all send` pasted on both, K disconnected both (both kept receiving) | — | tested 2026-12-16, same run | a laptop left out when the one it sits beside didn't connect (seen by hand, reason printed). v1's one-laptop `control`, now through the same loop, re-tested 2026-12-16: crossing, G, H, C, K |
| A laptop that stops reading (its `receive` suspended) doesn't freeze `control` | automated (Windows): a laptop stalled in a clipboard read makes the PC's send fail in 5 s | — | — | found by hand 2026-12-16 (Ctrl+Z reached Kali's `receive` terminal); fixed in `c16b7c7`, not yet re-tried by hand |
| Input: laptop's own kill switch, `kill` and the hotkey (D-73) | not yet tried by hand; automated suite 392/392 | — | not yet tried by hand; automated suite 392/392 | the hotkey needs GNOME's global shortcuts portal (version 1 present on both laptops, checked 2026-12-16) |
| Input: edge needs held keys (`gremlan settings edge`), each side its own | tested 2026-12-16 (by hand: works) | tested 2026-12-16 (by hand: works) | not yet tried | |
| Input: expired grant stops input | not yet tried | not yet tried | tested 2026-12-16: 1-minute grant, input stopped, connection ended (by hand) | |
| Input: grant running out: warning, then extend with the code (D-58) | tested 2026-12-16 (8ac1104): the code extended control; no answer ended it after the window (by hand). Pushing at the edge during the window made the cursor jump to the PC screen's middle: fixed (crossing paused until the new grant); fix re-tried 2026-12-16, no jump (by hand) | — | not yet tried | "something else = no" and the warning not separately noted |
| Input: asking while someone controls (D-61): the controlling PC can't ask again; another device's request pauses its input and needs the 4-digit code | not yet tried | — | not yet tried | needs a second paired device (or a second `gremlan control` from the same PC: refused) |
| Input: laptop locked: nothing injected | tested 2026-12-16 (by hand: crossed, could use nothing) | tested 2026-12-16 | tested 2026-12-16 (by hand) | before D-55 the PC kept input until the hotkey or held Ctrl |
| Input: laptop locked: PC takes input back and says so (D-55) | tested 2026-12-16: lock and unlock (by hand) | not yet tried | tested 2026-12-16: crossed to locked Kali, mouse came straight back (by hand) | cross to the locked laptop, and lock it while controlling; the grant stays after unlock |
| Three machines: both laptops receiving, the PC controls one, then the other | tested 2026-12-16 (self-test: a temporary program drove the PC side; laptops' answers typed by Claude; the Fedora laptop on port 4251 beside the `receive` already running there) | — | tested 2026-12-16 (same run; the first try injected nothing, most likely because the screen was locked at that moment; the second worked) | the other laptop logged nothing during each session |
| Three machines: the PC holds both laptops at once (library level, not `gremlan control`) | tested 2026-12-16: both granted and moved at the same time | — | tested 2026-12-16 (same run) | `gremlan control` runs one laptop per process; two at once on the PC untried (both would hook the mouse) |
| Three machines: each laptop's shared folder from the PC | tested 2026-12-16: listed | — | tested 2026-12-16: refused `NotShared` (Kali shares nothing) | |
| Pairing and pinned keys | tested 2026-12-15: same code on both screens; each saved the other's key; the Fedora laptop allows the PC input, the PC allows the Fedora laptop nothing; both lists `0600`/owner-only | not yet tried | tested 2026-12-16: `pair --listen` / `pair 192.0.2.12`, codes matched (by hand) | port 4250: Fedora's FedoraWorkstation zone allows TCP 1025-65535 |
| Capability refused by receiver | tested 2026-12-16: the PC (no folder access given to the laptop) refused ls, download, upload, mkdir and delete as not allowed (self-test program); earlier: a clipboard-only device refused control | not yet tried | not yet tried | the laptop refusing a read-only PC's change is untried |
| Clipboard portal on the laptop (probe, not gremLAN itself) | tested 2026-12-16, GNOME 50.6: RemoteDesktop v2 session with no devices (`types 0`) + Clipboard v1; after the maintainer allowed the dialog: read (32 bytes), write (pasted "gremLAN portal probe"), new copy noticed (`SelectionOwnerChanged`, not owner) | — | not yet tried | probe removed afterwards |
| Clipboard text: shortcut both ways, `send`/`get` on the PC (`get` removed 2026-12-20) | tested 2026-12-16 PC -> Fedora (re-paired with clipboard both ways, GNOME dialog allowed) | — | tested 2026-12-16: both ways (by hand) | |
| Clipboard `send` on the laptop | tested 2026-12-16 after the fix in `09e94a2` (failed before: os error 11, non-blocking pipe) | — | not yet tried | |
| Clipboard auto mode (sent on crossing, both ways) | tested 2026-12-16 (`clipboard = auto` on both) | tested 2026-12-16 | not yet tried | |
| Secret-marked copy refused on the PC (shortcut prints "Clipboard not sent") | tested 2026-12-16 with a test program setting the Windows mark | n/a | not yet tried | |
| KeePassXC copy refused on the laptop (KDE password hint) | n/a | tested 2026-12-16 (by hand: passwords were refused) | not yet tried | |
| Clipboard permission kept across restarts | failing 2026-12-16, by design of GNOME 50: the dialog returns every start even with "remember" ticked; registering an app ID didn't help. xdg-desktop-portal-gnome 50.0 saves a session only with devices or screen-cast streams | — | not yet tried | known limit, README |
| PC clipboard backend (read, write, secret marks incl. unreadable ones, size cap) | tested 2026-12-16 on the PC, again after the review fixes: `cargo test -p gremlan-clipboard --test windows -- --ignored` | n/a | not yet tried | |
| Clipboard portal after the review fixes (`2306539`, D-43 `69cbb92`) | — | tested 2026-12-16 (receive restarted on the new binary; auto mode and secret test) | not yet tried | |
| Shared folder: PC lists and downloads the laptop's (`ls`, `download`) | tested 2026-12-16 (by hand) | tested 2026-12-16 (serving) | not yet tried | re-paired with folder access, `share` set on both |
| Shared folder: PC makes a folder and uploads with modify; laptop's log shows it (version 1) | tested 2026-12-16 | tested 2026-12-16 (log: made folder, uploaded version 1) | not yet tried | |
| Shared folder: `upload --replace` | tested 2026-12-16 | tested 2026-12-16 (log: replaced, version 2) | not yet tried | |
| Shared folder: nested `mkdir nestTest/test/nest` (`4c67bfb`) | tested 2026-12-16 | tested 2026-12-16 (log: each folder made) | not yet tried | |
| Shared folder: `upload <file> <new path>` like cp, then `--replace` there (D-48) | tested 2026-12-16 | tested 2026-12-16 (log: uploaded nestTest/test/nest/hehe.txt version 1, replaced version 2) | not yet tried | failed before D-48 (the path was taken as a folder only) |
| Shared folder: delete | tested 2026-12-16 | tested 2026-12-16 (log: deleted nestTest/test/nest/hehe.txt) | not yet tried | |
| Shared folder: laptop uses the PC's folder (from `gremlan receive`) | not yet tried | not yet tried | not yet tried | not hand-tested for v1 (D-63): the same folder code tested PC -> Fedora, and the automated suite covers this direction (`the_laptop_uses_the_pcs_folder_by_what_the_pc_allowed_it`); the PC gave the laptop no folder access at pairing |
| Shared folder: read-only device refused a change | not yet tried | not yet tried | not yet tried | |
| Shared folder: device with no folder access refused everything (ls, download, upload, mkdir, delete) | tested 2026-12-16 (PC refused; Claude's self-test program, laptop side over an SSH tunnel) | tested 2026-12-16 (asked) | not yet tried | the PC's pairing gives the laptop no folder access |
| Shared folder: Bangla and emoji names; a folder uploaded and downloaded whole | tested 2026-12-16 PC -> laptop (self-test program against the `receive` already running there: 4 files, byte-identical round trip) | tested 2026-12-16 (serving) | not yet tried | laptop -> PC waits for folder access |
| Shared folder: longest names and paths (255-byte Bangla name, deep path); one byte more refused before sending | tested 2026-12-16 PC -> laptop (round trip intact; 256 bytes and a 1039-byte path refused on the PC) | tested 2026-12-16 (stored on ext4) | not yet tried | automated: a Windows path over 260 characters works |
| Shared folder: `cancel` mid-transfer leaves nothing | tested 2026-12-16 PC -> laptop: cancelled `upload --replace` left the old file (same hash, no version 2), cancelled download left no file | tested 2026-12-16: no `.gremlan-` temp files | not yet tried | |
| Shared folder speed over the LAN | tested 2026-12-16: 200 MB up 17.8 s, down 17.2 s (about 11 MB/s) | tested 2026-12-16 | not yet tried | loopback: 59 MB/s up, 83 MB/s down; the LAN link sets the pace |
| Manual connect by IP | tested 2026-12-15 and after: every real run used `gremlan pair <ip>` and `gremlan control <ip>` (192.0.2.11) | tested (serving) | tested 2026-12-16: `control 192.0.2.12` (by hand) | |
| Finding machines (`find`, pairing with no address, `control <name>`) | not yet tried | — | not yet tried | `find` saw a listening gremLAN on the same Windows PC, 2026-12-20; needs UDP 4250 let in |
| Lock check on desktops other than GNOME (D-107) | — | — | — | KDE, Cinnamon, MATE, XFCE, Sway, Hyprland: not yet tried. The D-Bus code ran in WSL against stand-in services for GNOME, KDE, XFCE and no answer at all, 2026-12-20 |
| PC controls a Windows machine (the Fedora laptop, booted into Windows): crossing, pointer, click, scroll, typing, special keys, crossing back | tested 2026-12-16 (Windows 11 to Windows, by hand: "they all work") | | | v2 (D-87). Not yet tried: the kill switch hotkey on either side, the lock-screen pause, Ctrl+Alt+Del and administrator windows |
| The clipboard shortcut on the receiving machine's own keyboard (sends its clipboard) | not yet tried (automated tests 2026-12-20, Windows) | — | not yet tried | |
| A Windows receiver's clipboard (both ways), shared folder and notifications | not yet tried | | | v2. Built 2026-12-19; refused on purpose until then |
| A Linux machine controls another machine (Linux capture), clipboard included | not yet tried | | | v2 (D-88): the InputCapture portal was proven by a throwaway spike on the Fedora laptop (D-89); the module is built and has not run on a desktop yet |

Conditions still to cover: Wi-Fi client isolation, blocked multicast, elevated windows and lock
screen on the PC, keyboard layouts (including Bangla), sleep and resume.

## The window (v2)

| Screen | State |
|---|---|
| The window (gremlan-app): Home starts and stops control; Devices; Settings and the theme | tested on the PC, 2026-12-16 |
| The window: Clipboard screen (per laptop, send to all) and Folder screen (list, download, upload) | not yet tried |
| The window: Pair screen, and recording a hotkey | not yet tried (automated tests 2026-12-19) |
