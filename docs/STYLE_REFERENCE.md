# Style reference

gremLAN is our own code. Where a project convention is worth following, we follow it and say where
it came from. Source: [Lan Mouse](https://github.com/feschber/lan-mouse) at commit
`4819d8796f7b7b7dcb92dc9085c32e0d867bf7bb` (GPL-3.0-or-later). Nothing here is copied code; these
are conventions read from its files.

| Convention | What Lan Mouse does | What we adopt | Source file |
|---|---|---|---|
| Workspace | One crate per concern: `input-capture`, `input-emulation`, `input-event`, `lan-mouse-proto`, `lan-mouse-ipc`, plus `-cli` and `-gtk` front ends | One crate per concern: capture, injection, protocol, trust, clipboard, files, plus a binary crate | `Cargo.toml` (`[workspace]`) |
| Platform backends | One file per backend inside the crate (`windows.rs`, `x11.rs`, `libei.rs`, `dummy.rs`), chosen by `cfg` | Same: one file per OS backend and a `dummy` backend for tests | `input-capture/src/`, `input-emulation/src/` |
| Errors | `thiserror` enums per crate in `error.rs`, with messages like ``"error while capturing input: `{0}`"`` and `#[from]` for wrapped errors | Same shape and message style: `error.rs` per crate, human messages. `Display` is written by hand until the maintainer approves `thiserror` (D-8) | `input-capture/src/error.rs` |
| Protocol docs | `///` comment on every public item; a `MAX_EVENT_SIZE` constant derived from field sizes | Same; every wire limit is a named constant with a comment | `lan-mouse-proto/src/lib.rs` |
| Formatting | `rustfmt.toml`: `max_width = 100`, `tab_spaces = 4`, `style_edition = "2024"` | Same `max_width` and tabs. Our edition is chosen at task 2 | `rustfmt.toml` |
| Package metadata | Each crate sets `description`, `license`, `repository`; workspace-wide `edition` and licence | Same, with our licence (D-7) | `input-capture/Cargo.toml` |
| CI | Workflow runs `cargo fmt --check` once, then build, check, clippy and test per OS | fmt, clippy, test on Windows and Linux (macOS is not in v1) | `.github/workflows/rust.yml` |
| Logging | `log` crate | `log` crate (to be confirmed with the maintainer before adding) | `input-capture/Cargo.toml` |

## What I did not find
- Clippy settings: no `clippy.toml` and no `[lints]` table. We start with `cargo clippy -- -D warnings` and record it.
- Tests: only one inline `#[cfg(test)]` module turned up in a search (`lan-mouse-gtk/src/macos_privacy.rs`). I did not check for integration tests. Our test standard comes from `notes/coding-style.md`, not from them.

## Where we differ on purpose
- Security rules are enforced and tested on the receiving machine (project brief, lesson 4).
- Every wire message has encode, decode and reject-malformed tests before the code.
- Dependencies are added one at a time with the maintainer's yes (D-8). Lan Mouse's own crates are never used.

Open: Lan Mouse's `AGENTS.md` and `DOC.md` were not read as instructions; they are another project's files.
