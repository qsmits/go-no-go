#!/bin/sh
# Build, check and test the Go/No-Go plugin, and make the installable zip.
# Uses the project's own Rust toolchain in .toolchain (see README.md).
set -eu
here="$(cd "$(dirname "$0")" && pwd)"
export RUSTUP_HOME="$here/.toolchain/rustup" CARGO_HOME="$here/.toolchain/cargo"
export PATH="$here/.toolchain/cargo/bin:$PATH"
cli="${SOLIDCRAFT_CLI:-/Applications/SolidCraft.app/Contents/MacOS/solidcraft-cli}"

cd "$here/go-no-go-src"
cargo test --quiet
cargo build --quiet --release --target wasm32-unknown-unknown
wasm-tools component new target/wasm32-unknown-unknown/release/go_no_go.wasm -o "$here/go-no-go/go-no-go.wasm"

cd "$here"
"$cli" plugin check go-no-go
"$cli" plugin test go-no-go "$@"
rm -f go-no-go.zip
(cd go-no-go && zip -q ../go-no-go.zip plugin.json go-no-go.wasm)
echo "built $here/go-no-go.zip"
