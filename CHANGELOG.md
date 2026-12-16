# Changelog

All changes users will notice, newest first. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow semver with
gremLAN's meaning of breaking: a PC and a laptop on different majors can't talk, or saved
pairings or settings must be redone. Before 1.0.0 a minor version may break.

## Unreleased

### Added
- The laptop has its own kill switch: type `kill` in `receive`, or press the kill switch hotkey
  (Ctrl+Alt+Shift+K by default, through the desktop's global shortcuts portal). Every
  connection closes, every key is released, and `receive` stops.

## 0.1.0 · 2026-12-16

The first complete version: pairing with pinned keys, a Windows PC controlling Linux laptops
(edge or hotkey, kill switch, timed grants with a code to extend), a shared clipboard, and one
shared folder per machine. Details in [`docs/FEATURES.md`](docs/FEATURES.md).
