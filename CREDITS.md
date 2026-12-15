# Credits

gremLAN is original code. These projects shaped it; each idea is listed with where it came from.

## Lan Mouse (GPL-3.0-or-later) - https://github.com/feschber/lan-mouse
- Workspace split by concern (capture, emulation, event, protocol), one backend file per platform.
- `thiserror` error enums per crate with human messages.
- `rustfmt` line width and the CI shape (fmt once, then build/clippy/test per OS).
- Linux evdev key and button codes as the single key format on the wire, converted once by the
  sender (`gremlan-proto`).
- Scroll measured in 120ths of a notch (`gremlan-proto`).
