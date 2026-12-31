#!/bin/sh
# Build and open the app, using the Rust kept in .toolchain/.
# Extra options go to cargo truce run, e.g. ./run.sh -- --buffer 64
set -e
cd "$(dirname "$0")"
export RUSTUP_HOME="$PWD/.toolchain/rustup"
export CARGO_HOME="$PWD/.toolchain/cargo"
export PATH="$PWD/target/tools/bin:$RUSTUP_HOME/toolchains/stable-aarch64-apple-darwin/bin:$PATH"
exec cargo truce run "$@"
