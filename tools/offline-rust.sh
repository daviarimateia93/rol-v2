#!/usr/bin/env bash
# Runs a command with the offline Rust toolkit (docs/CONVENTIONS.md, section 3a), for a machine where
# crates.io cannot be reached: the pinned toolchain, `cargo-deny` and a cache of every crate in Cargo.lock,
# with Cargo told never to touch the network.
#
#   tools/offline-rust.sh cargo xtask check      run any command with the toolkit first on PATH
#   tools/offline-rust.sh --available            exit 0 when the toolkit is complete, silently
#   tools/offline-rust.sh --env                  print the environment as `export` lines (for `eval`)
#
# The toolkit lives in $ROL_OFFLINE_RUST, by default ~/.cache/rol-v2/offline-rust:
#   rustup-home/                              RUSTUP_HOME, with the channel of rust-toolchain.toml and its targets
#   cargo-home/                               CARGO_HOME: rustup's proxies in bin/ and registry/ with every crate
#   cargo-deny-<version>-<target>/cargo-deny  the prebuilt binary of the version docs/PLAN.md, section 7 names
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd -P)
tools="${ROL_OFFLINE_RUST:-$HOME/.cache/rol-v2/offline-rust}"
channel=$(sed -n 's/^channel *= *"\(.*\)"/\1/p' "$root/rust-toolchain.toml" 2>/dev/null | head -n 1)
deny_dir=$(compgen -G "$tools/cargo-deny-*" 2>/dev/null | sort | tail -n 1 || true)

# what is missing, one thing a line; empty when the toolkit is complete
missing() {
  [ -n "$channel" ] || echo "the channel of rust-toolchain.toml"
  [ -x "$tools/cargo-home/bin/cargo" ] || echo "$tools/cargo-home/bin/cargo (rustup's proxy)"
  compgen -G "$tools/rustup-home/toolchains/$channel-*" >/dev/null 2>&1 \
    || echo "the toolchain $channel in $tools/rustup-home"
  [ -n "$deny_dir" ] && [ -x "$deny_dir/cargo-deny" ] || echo "a cargo-deny-* directory with the cargo-deny binary in $tools"
  compgen -G "$tools/cargo-home/registry/cache/*/*.crate" >/dev/null 2>&1 \
    || echo "the crates in $tools/cargo-home/registry/cache"
}

setup() {
  export RUSTUP_HOME="$tools/rustup-home"
  export CARGO_HOME="$tools/cargo-home"
  export CARGO_NET_OFFLINE=true
  export PATH="$CARGO_HOME/bin:$deny_dir:$PATH"
}

case "${1:-}" in
  "")
    echo "usage: tools/offline-rust.sh <command...> | --available | --env" >&2
    exit 2
    ;;
  --available)
    [ -z "$(missing)" ]
    exit $?
    ;;
esac

if [ -n "$(missing)" ]; then
  {
    echo "tools/offline-rust.sh: the offline Rust toolkit in $tools is incomplete. Missing:"
    missing | sed 's/^/  - /'
    echo "How to build it: docs/CONVENTIONS.md, section 3a (ROL_OFFLINE_RUST points elsewhere)."
  } >&2
  exit 3
fi

case "$1" in
  --env)
    setup
    for name in RUSTUP_HOME CARGO_HOME CARGO_NET_OFFLINE PATH; do
      printf 'export %s=%q\n' "$name" "${!name}"
    done
    ;;
  *)
    setup
    exec "$@"
    ;;
esac
