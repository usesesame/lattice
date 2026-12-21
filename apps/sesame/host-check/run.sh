#!/usr/bin/env bash
set -euo pipefail
umask 077
if [[ $# != 1 || $(uname -s) != Linux ]]; then
    echo 'On Linux, pass the path to the Sesame desktop checkout.' >&2
    exit 2
fi
desktop=$(realpath -- "$1")
revision=92d9b2c7e20be131a2c83921a44df358756b80be
git --no-replace-objects -C "$desktop" cat-file -e "$revision^{commit}"
cd "$(dirname "$0")"
root=$(realpath ../../..)
mkdir -p "$root/target"
stage=$(mktemp -d "$root/target/disposable.XXXXXXXX")
trap 'rm -rf -- "$stage"' EXIT
trap 'exit 130' INT TERM HUP
mkdir "$stage/desktop"
git --no-replace-objects -C "$desktop" archive "$revision" -- design/fonts design/tokens.css src/app.css \
    src-tauri/sesame-app src-tauri/sesame-core src-tauri/sesame-sync |
    tar -xf - -C "$stage/desktop"
cp Cargo.toml.in "$stage/Cargo.toml"
cp -R Cargo.lock src "$stage/"
export CARGO_TARGET_DIR="$root/target/disposable-build"
export CARGO_HOME=${CARGO_HOME:-$HOME/.cargo} RUSTUP_HOME=${RUSTUP_HOME:-$HOME/.rustup}
scratch=$(mktemp -d /tmp/lattice-fixture.XXXXXXXX)
trap 'rm -rf -- "$scratch" "$stage"' EXIT
export HOME=$scratch TMPDIR=$scratch XDG_DATA_HOME=$scratch/data XDG_CONFIG_HOME=$scratch/config
export XDG_CACHE_HOME=$scratch/cache XDG_STATE_HOME=$scratch/state
unset SESAME_VAULT_PATH SESAME_HOME
cd "$stage"
cargo test --locked --offline --lib -- --test-threads=1
