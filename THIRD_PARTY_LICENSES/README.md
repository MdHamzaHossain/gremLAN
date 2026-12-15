# Third-party licences

One entry per dependency, added in the same commit as the dependency (D-8). Each crate is
dual-licensed; both texts are kept.

| Crate | Version | Licence | Used by | Why | Files |
|---|---|---|---|---|---|
| windows-sys | 0.101.0 | MIT OR Apache-2.0 | input-capture (Windows only) | Win32 keyboard and mouse hooks | `windows-sys-MIT.txt`, `windows-sys-Apache-2.0.txt` |
| windows-link | 0.101.0 | MIT OR Apache-2.0 | pulled in by windows-sys | linking to Windows DLLs | `windows-link-MIT.txt`, `windows-link-Apache-2.0.txt` |
| libc | 0.2.191 | MIT OR Apache-2.0 | input-injection (Linux only) | `open`, `ioctl` and `write` on `/dev/uinput` | `libc-MIT.txt`, `libc-Apache-2.0.txt` |
