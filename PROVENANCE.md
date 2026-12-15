# Provenance

Every idea or piece taken from another project. Kind is `idea` or `code`. No code has been taken.

| Source | Link | Licence | Kind | What we took | Our file |
|---|---|---|---|---|---|
| Lan Mouse `4819d87` | https://github.com/feschber/lan-mouse | GPL-3.0-or-later | idea | Crate-per-concern workspace, backend-per-file, `thiserror` errors, rustfmt width, CI shape | `docs/STYLE_REFERENCE.md` (code files arrive in task 2) |
| Lan Mouse `4819d87` | https://github.com/feschber/lan-mouse (`input-event/src/lib.rs`, `input-event/src/scancode.rs`) | GPL-3.0-or-later | idea | evdev codes as the wire key format; 120-per-notch scroll units. Our encoding, limits and validation are our own | `gremlan-proto/src/event.rs` |
| Lan Mouse `4819d87` | https://github.com/feschber/lan-mouse (`input-capture/src/windows/event_thread.rs`) | GPL-3.0-or-later | idea | `WH_KEYBOARD_LL`/`WH_MOUSE_LL` hooks on their own thread, swallowing events while forwarding. Our state, crossing and release rules are our own | `input-capture/src/windows.rs` |
| Deskflow (Synergy lineage) | https://github.com/deskflow/deskflow | GPL-2.0 | idea | Park the cursor at the screen centre while remote, read moves as offsets. Not verified against their current source; recalled from the Synergy design | `input-capture/src/windows.rs` |
