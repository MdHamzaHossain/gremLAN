# Threat model

Who could attack gremLAN, what stops them, and which test shows it. Last checked against the code:
2026-12-20. Reviewed by AI tools (Puku, Copilot); no independent human security audit yet.

## In three lines
1. **Who might lie to this machine:** any device on the same network (venue Wi-Fi, a teammate's
   laptop, a compromised gadget), a device in the middle of the connection, and even a device we
   paired, asking for more than it was given.
2. **What they would gain:** typed keys on the receiving machine are commands run as its user
   (remote input is remote code execution); plus the clipboard (passwords), files, and a reboot
   through Magic SysRq.
3. **What stops them:** a Noise handshake against pinned device keys, before any message is read;
   capabilities and a time-limited input grant checked **by the receiver, on every message**;
   Noise's message counters, which reject replayed and reordered messages.

## Assets
| Asset | Where | Why it matters |
|---|---|---|
| Keyboard and mouse of the receiving machine | `input-injection` | Typing = running commands as the user |
| Clipboard | `gremlan-clipboard` (task 5) | Often holds passwords and tokens |
| Shared folders | `gremlan-files` (task 6) | Read and write the user's files |
| Device private key | key file on each machine | Whoever has it can pose as that device |
| Pairing list (pinned keys, capabilities) | trust store file | Editing it grants capabilities |

## Threats and what stops each
Each row names the test that proves it.

| ID | Threat | Stopped by | Test |
|---|---|---|---|
| T1 | Unpaired device connects and sends input | Handshake completes, then the peer's static key is not pinned: connection closed before any message is decoded | `an_unpaired_device_is_refused_by_the_receiver`, `an_unpaired_pc_cannot_connect` |
| T2 | Device in the middle (ARP spoofing) poses as the PC | It can't complete Noise XX without the PC's private key; a wrong static key is T1 | `a_responder_with_the_wrong_key_is_refused_before_we_reveal_ours`, `the_pc_refuses_a_laptop_whose_key_it_did_not_pin` |
| T3 | Recorded messages replayed, in the same or a new session | Noise transport nonces: a repeated or reordered message fails to decrypt. A new session has new keys, so old messages are noise | `a_replayed_message_is_rejected`, `a_message_from_an_old_session_is_rejected` |
| T4 | Paired clipboard-only device (teammate) sends input | Receiver checks the sender's capabilities on every message, not the sender's claim | `a_device_paired_for_clipboard_only_cannot_type`, `a_pc_paired_without_input_is_refused_without_asking_the_user` |
| T5 | Input continues after the grant expires, or the controller vanishes mid-drag | Grant has an expiry checked per message; on expiry or disconnect the receiver releases all keys | `an_expired_grant_stops_input_and_releases_keys`, `a_dropped_connection_releases_held_keys` |
| T6 | Two controllers at once | Only one device holds an input grant at a time. A second device's request is asked of the laptop's user like any other; if they allow it, the first grant ends and its PC is told (`Ended`), so there is never more than one | `a_second_granted_pc_ends_the_first_ones_control` |
| T7 | Malformed or oversized messages crash or confuse the receiver | Strict decoding (`gremlan-proto`), length-bounded frames | 20 tests in `gremlan-proto/tests/event.rs` |
| T8 | Input reaches the kernel (Magic SysRq reboot) | Receiver drops non-modifier keys from a SysRq press until SysRq and Alt are both up, matching the kernel (D-16, D-19) | 9 tests in `input-injection/tests/translate.rs` |
| T8b | Input reaches power or radio control (suspend on Fedora's power key, Wi-Fi off) | Receiver never injects or advertises power, sleep, suspend, radio and wake keys (D-19) | `power_sleep_suspend_and_radio_keys_are_never_injected` |
| T9 | Pairing intercepted (someone pairs as the PC during pairing) | Both screens show a 6-digit code derived from the handshake; the user confirms they match. A device in the middle runs two handshakes, so its two codes match only by chance: about 1 in a million per attempt, and it gets one attempt per pairing (the same strength as Bluetooth's numeric comparison) | `tests/pairing.rs` |
| T10 | Key file or trust store read or changed by another local user | File permissions: owner-only on Linux, an owner-only access list on Windows | `a_key_file_others_can_read_is_refused`, `a_saved_key_file_is_private_to_its_owner` |
| T11 | Captured keys leak on the PC: the PC sends keystrokes (passwords) to the wrong machine | Input only flows to a device the user crossed to, over its pinned channel | covered by T1/T2 |
| T12 | Software on the PC injects input to drive the laptop | Injected events are never forwarded (`input-capture/src/windows.rs`) | manual (needs a person) |
| T13 | A paired device reads a clipboard it shouldn't (passwords) | Each machine sends its clipboard only to a device it allowed `clipboard-out`; the laptop never while locked (checked again after the read, which can take seconds); the laptop answers a request only from the device its user granted input this session. A copy marked secret by a password manager, or from a program in `clipboard-ignore`, never leaves (D-36) | `a_pc_without_clipboard_out_cannot_read_it_even_while_in_control`, `a_pc_without_the_input_grant_cannot_ask_for_the_clipboard`, `a_locked_laptop_neither_gives_nor_takes_its_clipboard`, `a_secret_or_ignored_apps_clipboard_is_never_sent`, `the_pcs_clipboard_goes_only_to_a_laptop_with_clipboard_out_and_never_if_secret`, Windows marks: `gremlan-clipboard/tests/windows.rs` (run by hand) |
| T14 | A paired device fills a clipboard it shouldn't, hoping the user pastes a command | Each machine writes only from a device it allowed `clipboard-in`; the laptop also only from the device its user allowed control this session (D-43), and never while locked. Text only, at most 60,000 bytes, valid UTF-8, at most one text per 200 ms; a broken sequence ends the session | `a_pc_without_clipboard_in_cannot_write_it`, `a_pc_without_the_input_grant_cannot_fill_the_clipboard`, `laptop_text_is_refused_without_clipboard_in`, `broken_clipboard_pieces_end_the_session`, `gremlan-clipboard/tests/rules.rs` |
| T15 | A paired device reaches files outside the shared folder (`..`, `C:`, a link, a device name like `NUL`) | Paths are lists of names, each checked when decoded on both sides (no separators, `..`, `:`, control characters, Windows device names, trailing dot or space). The host walks each path from the folder down and treats any link or junction as "not found" (D-45) | `unsafe_or_unportable_names_are_refused`, `a_link_out_of_the_folder_is_never_followed` |
| T16 | A device allowed to read changes or deletes files, or one allowed nothing lists them | Every folder request is checked on the host against its own store: `folder-read` to list and download, `folder-modify` to upload, make folders, delete. No permission is told `NotAllowed` before anything else, so it doesn't learn whether a folder is shared (D-44) | `a_pc_allowed_only_read_cannot_change_anything`, `a_pc_without_folder_permission_cannot_even_list`, `the_laptop_uses_the_pcs_folder_by_what_the_pc_allowed_it` |
| T17 | A cut-off, lying or oversized transfer leaves a broken file that looks complete, or fills the disk | Uploads and downloads go to hidden temporary files, renamed into place only when complete (never over an existing download), deleted on any failure; more bytes than announced ends the connection; an upload bigger than the free space is refused first (D-44, D-46) | `an_upload_cut_off_halfway_leaves_nothing_on_the_laptop`, `a_download_cut_off_halfway_leaves_nothing_in_downloads`, `an_upload_with_more_bytes_than_announced_ends_the_connection_and_keeps_nothing`, `an_upload_bigger_than_the_free_space_is_refused_before_any_byte` |
| T18 | Folder traffic smuggled into a control session (or the reverse) | A connection's first message decides what it is; a folder message on a control connection, or `OpenFolder` later on, ends it (D-45) | `a_folder_message_on_a_control_connection_ends_the_session`, `opening_a_folder_later_in_a_control_session_ends_the_session` |
| T19 | Names or paths too long for the other system, or a hand-made message with a huge or deep path, break a transfer or the host | At most 255 bytes a name (both systems' limit), 1024 bytes and 32 folders a path, checked when typed, when encoded and when the host decodes. Windows paths past 260 characters work (Rust's standard library uses long-path form). In a folder sent or fetched whole, an entry that would be too long is skipped and reported, not fatal | `a_hand_made_path_too_deep_or_too_long_is_refused_when_decoded`, `the_longest_allowed_names_and_paths_work_and_longer_are_refused`, `entries_too_long_for_a_path_are_skipped_not_fatal`; test matrix |
| T20 | A paired machine misbehaves as a folder host or user: endless listings, many connections at once, hostile answers that crash a command, a `cancel` that stops the wrong transfer or nothing | The asking side stops a listing past 10,000 entries; one device may have 4 folder connections served at once; the top folder is never asked about; a crashed command frees the terminal; `cancel` stops only the transfer in use, also while it is still connecting; a full change log is set aside as `.old` instead of turning sharing off (review 2026-12-16, `reviews/puku-files.md`) | `a_hostile_host_cannot_send_an_endless_listing`, `one_device_cannot_open_folder_connections_without_end`, `upload_to_the_top_does_not_crash_whatever_the_host_answers`, `a_command_that_panics_frees_the_terminal`, `cancel_stops_only_the_transfer_in_use`, `cancel_before_the_connection_is_made_still_stops_the_command`, `a_log_past_its_limit_is_set_aside_and_a_new_one_starts` |
| T21 | A compromised machine hands over a program or macro document that runs with one double-click; or a device allowed to ask for control keeps the prompt up | Files downloaded on Windows carry the browser's mark of the web (`Zone.Identifier`, zone 3), so Windows warns and Office uses Protected View; Linux downloads are never made executable. After the user refuses control, that device isn't asked again for 60 s, and folder commands typed while the question is up run instead of answering it (D-53) | `a_download_on_windows_is_marked_as_from_another_computer`, `after_a_no_the_device_is_not_asked_again_for_a_while` |
| T22 | Someone on the network fakes or watches discovery | An answer only suggests an address: the pinned key and the pairing code still decide. A machine answers only while pairing or receiving, only to local addresses, with less data than it was sent; hostile answers are dropped. **It does tell the network this machine's name and that it runs gremLAN**; `discoverable = off` stops that | `only_a_full_length_question_is_answered_and_the_answer_is_smaller`, `broken_or_hostile_answers_are_ignored`, `nothing_answers_once_the_machine_stops_listening` |

**A locked controller's clipboard is left alone.** `control` checks its own lock before writing a
clipboard it is sent, and counts an unknown state as locked
(`laptop_text_is_not_written_while_the_pc_is_locked`).

**A PC that stops reading is cut off.** The laptop writes to each PC from that session's own
thread, through a queue of at most 64 messages; a PC that lets it fill is disconnected, so it can
never hold up the grant clock or other PCs (`a_pc_that_stops_reading_does_not_freeze_the_laptop`).

**Shared folders: what a modify-device can do.** A device allowed `folder-modify` can replace and
delete anything in the shared folder, by the maintainer's choice (D-44). Changes are logged on the host
with who, what, when and the file's version, but old contents are not kept: keep backups of what
matters. A program on the host itself could swap a folder for a link between the check and the
use; that needs code already running on the host, which is outside this model.

**Clipboard limits, stated plainly.** Secret marks are a courtesy: a password manager that sets
none of them is caught only by the ignore list, and on the laptop the copying program's name is
not known (Wayland doesn't say), so there the marks are the only filter. A device with
`clipboard-in` can still put a convincing command on your clipboard; you allowed it, and gremLAN
prints a line each time it happens. Allow `clipboard-in` only to machines you control.

## Rules for the trust layer
Each rule names the review finding that produced it.
1. **Pin the handshake's static key.** The receiver looks the peer up by the static public key
   Noise authenticated, never by a name or id the peer sends (threat-model F9).
2. **A grant is a tuple:** (device key, capability, session, expiry), held by the receiver. Editing
   the trust store or ending the session revokes it (F2). Ending the session takes effect at
   once; `receive` reads the trust store when it starts, so an edit takes effect at its next
   start (review 2026-12-16).
3. **Input only after `Enter`.** The receiver refuses input from a granted device until it has
   sent `Enter` in this session, and sets "controlled by <device>" then; `Leave`, `ReleaseAll`,
   expiry and disconnect clear it. The visible indicator reads this state (F3, F8). The
   terminal line always shows it; desktop notifications can be turned off
   (`notifications = off`, D-59), which leaves only that line.
4. **The receiver has its own clock.** Grant expiry fires from a local timer, not only when a
   message arrives, and releases every held key (F6). The laptop's user is warned a minute
   before. At expiry input stops at once; the user may extend the grant within the extend
   window (D-58, `extend-window`, default 30 s), but only from the laptop: the PC's input is
   refused while asking, and the answer is a code shown only then, so text the PC typed into
   the terminal earlier can't answer it.
5. **Frames are bounded.** Each frame has a length limit well under Noise's 65,535 bytes, and the
   receiver limits events per second (F7).
6. **Pairing code:** derived from the Noise handshake hash (so a device in the middle gets a
   different code), at least 6 digits, one attempt per pairing, pairing mode times out (F4).
7. **Key file permissions:** owner-only on Linux (`0600`), and an explicit owner-only DACL on
   Windows rather than the inherited profile ACL (F10).

## The encrypted channel
`gremlan-trust/src/channel.rs`, tests in `gremlan-trust/tests/channel.rs`, three deliberate
breaks caught (pin check off, frame check off, channel continuing after a failure).
- T1, T2: only a pinned key gets a channel; the dialling side checks the answering side's key
  before revealing its own.
- T3: replayed, reordered, altered and previous-session messages fail to decrypt, and the channel
  is dead after the first failure.
- Frames are 1 to 4,096 bytes, checked before the body is read.
- Protocol version is bound in the handshake prologue.
- Known property of XX: the answering machine (laptop) reveals its public key to anyone who
  connects. A public key is not a secret, but it lets someone on the LAN recognise the device.

## The receiver's gate
`gremlan-trust/src/gate.rs` and `store.rs`; tests in `gremlan-trust/tests/gate.rs` and
`store.rs`; seven deliberate breaks caught, one per rule.
- T4, T5: input needs the `Input` capability (looked up on every event) **and** a grant from the
  laptop's user for that device in that session; neither alone is enough.
- T6: grants expire on the laptop's clock (`tick`), at most 8 hours; ending control releases
  every held key.
- Input only between `Enter` and `Leave`, from one session at a time; none while locked (D-21).
- At most 10,000 events a second; key releases always pass, so a flood can't leave a key stuck.
- Device names refuse control and invisible layout characters, so "controlled by <name>" can't be
  faked.
- The paired-device list is read strictly: one bad line refuses the whole file.
- `Leave` gives up control for now but keeps the grant; `Ended` is sent whenever the grant
  itself ends, including while the PC is back on its own screen (found on the first real run,
  2 tests in `tests/receiver.rs`).
- Extending a grant that ran out (D-57, D-58): the PC is told `Extending` and takes input
  back; nothing it sends is injected while the laptop's user is asked
  (`nothing_the_pc_sends_is_injected_while_the_user_is_asked`); only the fresh 4-digit code
  extends, 3 tries (`only_the_fresh_code_extends`, `the_code_gets_three_tries`); no answer
  within the window (checked at its deadline, `an_answer_after_the_window_does_not_extend`),
  the PC disconnecting, or another device being granted ends the question
  (`no_answer_within_the_window_ends_control`,
  `the_question_is_withdrawn_when_the_pc_disconnects`,
  `another_device_granted_while_asking_ends_the_first_ones_wait`).
- Asking while someone controls (D-61, review 2026-12-16 Copilot D57-2): before, a PC holding
  the grant could ask again and answer the laptop's "Allow? [y]" with its own keys, renewing
  itself. Now the grant holder (or a PC waiting to extend) is never asked about again
  (`a_pc_holding_the_grant_cannot_ask_again`,
  `a_second_connection_from_the_controlling_pc_is_refused_without_asking`,
  `a_pc_waiting_to_be_extended_cannot_ask_again`). Another device asking pauses everyone's
  input for the question, tells the controller `Asking`, and needs a fresh code
  (`another_device_asking_pauses_the_controllers_input_for_the_question`); a question nobody
  answers is given up after 2 minutes (`an_unanswered_question_does_not_pause_control_for_ever`).
  **Limits:** a PC that left the right code on the terminal line by luck (1 in 9,000 per try)
  would still need the user to press Enter on it; a PC that already started a program on the
  laptop during its grant can answer any question, as it can do anything the user can.
- How long the laptop listens (D-62): `gremlan receive` stops after `receive-timeout` minutes
  with nobody connected (30 by default; 0 never stops), or when the first session ends with
  `--once`, so port 4250 isn't left open by accident. Only a paired device's connection counts:
  a stranger's handshakes can't keep it running (`an_unpaired_device_cannot_keep_receive_awake`);
  it never stops while a device is connected (`receive_does_not_stop_while_a_device_is_connected`,
  `the_stop_rule`, `once_stops_when_the_first_session_ends`).
- Kill switch on the laptop (D-73): `Receiver::kill` ends every grant, releases every key, closes every
  session and folder connection, and makes `serve_until` return; afterwards a paired device can't
  connect or be asked, and input on an old connection injects nothing
  (`the_kill_switch_disconnects_everyone_and_stops_receive`, `after_the_kill_switch_nothing_more_gets_in`).
  It only reduces access, so it can't be abused by a PC that types the keys. The hotkey comes from the
  desktop's portal (on Windows, `RegisterHotKey`), not a keyboard read. The clipboard hotkey beside it
  does what `send` does: only devices allowed `clipboard-out` get the text, never while locked, and it
  runs on its own thread so it can't delay the kill switch (`tests/hotkey.rs`,
  `each_hotkey_runs_only_its_own_action`). A device in control could press it, as it could type `send`;
  the text still goes only to allowed devices. **Limit:** the hotkey is untested by hand; without a portal
  only the terminal's `kill` works.
- Several laptops (D-78 to D-82): each laptop is its own session with its own grant, checked by
  that laptop as before; laptops never connect to each other, and the PC routes. Moving laptop to
  laptop sends `ReleaseAll` and `Leave` to the first, and keys still held there are swallowed
  until released, so the second never gets a key it didn't see pressed
  (`a_key_held_on_one_laptop_never_reaches_the_next`). A paused or disconnected laptop is never
  entered (`a_paused_laptop_is_never_entered`, `a_disconnected_laptop_brings_input_home_and_stays_out`).
  The PC's kill switch closes every session. A laptop that stops reading can't freeze the
  others: sends to it fail after 5 s (`a_laptop_that_stops_reading_makes_the_pcs_send_fail_not_hang`).
  **Limit:** in clipboard auto mode a laptop's clipboard is passed on to the other laptops; each
  checks its own clipboard-in permission for the PC, but sees the text as coming from the PC, not
  from the laptop it was copied on.
- Kill switch (D-34, PC): left Ctrl+Alt+Shift+K by default, physical keys only (injected events
  are ignored like all others). Checked before the hotkey; brings input back, sends `ReleaseAll`
  and `Leave`, then the PC closes the connection, which ends the laptop's session and drops its
  grant, so reconnecting needs the laptop's user again (`closing_the_connection_drops_the_grant_so_the_user_is_asked_again`).
  Runs in the PC's hook thread, apart from the network loop. **Limit:** not yet its own process
  with a watchdog (plan.md); if gremlan itself hangs, Windows removing the slow hook and
  Ctrl+Alt+Del remain. The receiving machine has its own kill switch (D-73, above).
- The laptop tells the PC which keys its edge needs held to cross back (`Control::EdgeKeys`,
  D-32). The PC accepts at most 4 valid key codes, none twice. A hostile laptop could only make
  the edge return harder; the hotkey and the PC's own release never depend on it.

## Keys and pairing files on disk
`gremlan-trust/src/files.rs`; tests in `gremlan-trust/tests/files.rs`, run on
the PC and both laptops; breaks caught: privacy check skipped, Windows access list not set, Linux
files created `0644`.
- T10 (rule 7): the device key and the paired-device list are owner-only (Linux `0600`; Windows a
  protected access list with one entry, full access for the owner). Loading refuses either file if
  anyone else could read or change it.
- The key file holds only the private key; the public key is derived when it is read.
- Saves are atomic (temporary file, then rename) and never write through a planted link.
- Known limit: an administrator or root can still read both files.

## Not covered (known limits)
- **The lock check is only as good as the desktop's answer.** The receiver refuses input while
  locked (D-21), but Linux may report the lock slightly after the lock screen appears.
- **Linux desktops that can't say whether they are locked** (Sway, Hyprland, i3 and others) count as
  locked, so nothing gets in, until that machine's user sets `unknown-lock = allow`. gremLAN then still
  notices the common lockers by their process (`src/lock.rs`), **but a locker it doesn't know looks
  like an open screen**, and a device in control could type into it
  (`a_desktop_that_cannot_say_counts_as_locked_until_its_user_accepts_that`,
  `anyone_saying_locked_wins_even_where_the_user_accepted_the_risk`).
- **The PC's own lock screen and UAC prompts.** Tested 2026-12-16 with `capture_print` (Win+L
  on the PC, then mouse moved on the lock screen, then unlocked): no key was captured, the
  password included, **but the mouse was: it crossed twice on the lock screen.** So someone at a
  locked PC could move (and likely click) the laptop's pointer while a grant lasts. Fixed
  (D-65): the hook thread asks Windows every 200 ms whether the session is locked (fail closed:
  unknown counts as locked); while locked, input comes back to the PC and nothing crosses
  (`a_locked_pc_brings_input_back_and_stays_here_until_unlocked`,
  `unlocking_does_not_lift_the_laptops_pause_nor_the_other_way`,
  `this_unlocked_session_reads_as_unlocked`). **Limit:** up to 200 ms of mouse after Win+L can
  still cross. Re-tested by hand 2026-12-16: nothing captured while locked. UAC prompt tested 2026-12-16: nothing captured while it was up.
- **Malware on either machine** with the user's rights can read the key file and act as that
  device. gremLAN can't defend against its own user account being compromised.
- **Denial of service** on the LAN (connection floods). Bounded by timeouts and one session per
  device, not prevented.
- **Elevated windows on Windows** don't receive or give up hooked input (Windows' own rule).
