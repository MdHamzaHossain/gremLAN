#!/usr/bin/env bash
# Build the release binaries and write a SHA-256 checksum file next to them (D-54).
#
#   scripts/release.sh            -> dist/gremlan-windows-x86_64.exe, dist/gremlan-linux-x86_64,
#                                    dist/SHA256SUMS
#
# Run on the Windows PC (the Linux binary is cross-built, static musl). Nothing is signed or
# uploaded: publishing is done by hand.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --release
cargo build --release --target x86_64-unknown-linux-musl

mkdir -p dist
cp target/release/gremlan.exe dist/gremlan-windows-x86_64.exe
cp target/x86_64-unknown-linux-musl/release/gremlan dist/gremlan-linux-x86_64
(cd dist && sha256sum gremlan-windows-x86_64.exe gremlan-linux-x86_64 > SHA256SUMS && cat SHA256SUMS)
