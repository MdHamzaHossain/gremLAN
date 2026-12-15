# Provenance

Every idea or piece taken from another project. Kind is `idea` or `code`. No code has been taken.

| Source | Link | Licence | Kind | What we took | Our file |
|---|---|---|---|---|---|
| Lan Mouse `4819d87` | https://github.com/feschber/lan-mouse | GPL-3.0-or-later | idea | Crate-per-concern workspace, backend-per-file, `thiserror` errors, rustfmt width, CI shape | `docs/STYLE_REFERENCE.md` (code files arrive in task 2) |
| Lan Mouse `4819d87` | https://github.com/feschber/lan-mouse (`input-event/src/lib.rs`, `input-event/src/scancode.rs`) | GPL-3.0-or-later | idea | evdev codes as the wire key format; 120-per-notch scroll units. Our encoding, limits and validation are our own | `gremlan-proto/src/event.rs` |
| Lan Mouse `4819d87` | https://github.com/feschber/lan-mouse (`input-capture/src/windows/event_thread.rs`) | GPL-3.0-or-later | idea | `WH_KEYBOARD_LL`/`WH_MOUSE_LL` hooks on their own thread, swallowing events while forwarding. Our state, crossing and release rules are our own | `input-capture/src/windows.rs` |
| Deskflow (Synergy lineage) | https://github.com/deskflow/deskflow | GPL-2.0 | idea | Park the cursor at the screen centre while remote, read moves as offsets. Not verified against their current source; recalled from the Synergy design | `input-capture/src/windows.rs` |
| Lan Mouse `4819d87` | https://github.com/feschber/lan-mouse (`src/listen.rs`, `src/config.rs`) | GPL-3.0-or-later | idea | The listening side accepts only peers whose key fingerprint is in its own authorized list. Our Noise key pinning, refusal order and fingerprint format are our own | `gremlan-trust/src/channel.rs`, `gremlan-trust/src/identity.rs` |
| Noise Protocol Framework rev 34 | https://noiseprotocol.org/noise.html | public domain | idea | XX pattern; prologue binding (§6); channel binding by handshake hash (§11.2) for the pairing code | `gremlan-trust/src/channel.rs` |
| Mouse Without Borders (PowerToys docs) | https://learn.microsoft.com/en-us/windows/powertoys/mouse-without-borders | MIT | idea | "Easy Mouse": edge switching that can require Shift or Ctrl held. Our per-machine rule, any keys, the wire message and the settings file are our own | `input-capture/src/crossing.rs`, `src/settings.rs` |
| CopyQ (security docs) | https://copyq.readthedocs.io/en/stable/security.html | GPL-3.0-or-later | idea | Treat a copy carrying any of the password managers' "don't keep" marks as secret. Our refusal to send it, and the ignore list, are our own | `gremlan-clipboard/src/windows.rs` |
| Microsoft clipboard formats docs | https://learn.microsoft.com/en-us/windows/win32/dataxchg/clipboard-formats | docs | idea | Meaning and values of `ExcludeClipboardContentFromMonitorProcessing`, `CanIncludeInClipboardHistory`, `CanUploadToCloudClipboard` | `gremlan-clipboard/src/windows.rs` |
| Trojan Source (Boucher, Anderson 2021) | https://trojansource.codes | paper (CC BY 4.0) | idea | Direction overrides and invisible characters can disguise text; refused in device names. Our character list is our own | `gremlan-trust/src/store.rs` |
