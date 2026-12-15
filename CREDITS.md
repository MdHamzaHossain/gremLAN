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

## Deskflow (GPL-2.0, Synergy lineage) - https://github.com/deskflow/deskflow
Ideas only, never code (D-3).
- Parking the cursor at the screen centre while another machine has the input, and reading moves
  as offsets from it (`input-capture`, Windows).
