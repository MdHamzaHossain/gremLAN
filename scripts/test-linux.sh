#!/usr/bin/env bash
# Run the workspace tests on a Linux machine over SSH, without installing anything there.
#
#   scripts/test-linux.sh user@host [user@host ...]
#
# Builds static test binaries on this machine (target x86_64-unknown-linux-musl, linked with
# rust-lld, see .cargo/config.toml), copies them to ~/gremlan-test on each host, runs them, and
# prints each binary's result. Needs: `rustup target add x86_64-unknown-linux-musl` here, and
# SSH key login to each host.
#
# On Windows, the Windows OpenSSH tools are used so the Windows ssh-agent holds the key; they read
# "D:/..." as a host name, so files are copied one at a time from a staging folder.
set -euo pipefail

if [ "$#" -eq 0 ]; then
    echo "usage: $0 user@host [user@host ...]" >&2
    exit 2
fi

ssh_bin=ssh
scp_bin=scp
if [ -x /c/Windows/System32/OpenSSH/ssh.exe ]; then
    ssh_bin=/c/Windows/System32/OpenSSH/ssh.exe
    scp_bin=/c/Windows/System32/OpenSSH/scp.exe
fi

root="$(cd "$(dirname "$0")/.." && pwd)"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT

cd "$root"
# The window (gremlan-app) is Windows-first and needs WebKitGTK on Linux (D-83): not built here.
cargo test --workspace --exclude gremlan-app --target x86_64-unknown-linux-musl --no-run --message-format=json \
    2>/dev/null |
    python -c '
import json, os, shutil, sys
for line in sys.stdin:
    message = json.loads(line)
    path = message.get("executable")
    if message.get("reason") == "compiler-artifact" and path and message["profile"]["test"]:
        if os.path.exists(path):
            shutil.copy(path, sys.argv[1])
' "$stage"

failed=0
cd "$stage"
for host in "$@"; do
    echo "== $host"
    "$ssh_bin" -o BatchMode=yes "$host" 'rm -rf ~/gremlan-test && mkdir -p ~/gremlan-test'
    for file in *; do
        "$scp_bin" -q -o BatchMode=yes "$file" "$host:gremlan-test/"
    done
    if ! "$ssh_bin" -o BatchMode=yes "$host" '
        cd ~/gremlan-test
        result=0
        for test in *; do
            chmod +x "$test"
            ./"$test" -q 2>&1 | grep -E "test result|FAILED|panicked" || true
            ./"$test" -q >/dev/null 2>&1 || result=1
        done
        exit $result'; then
        failed=1
    fi
done
exit "$failed"
