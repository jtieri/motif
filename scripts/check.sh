#!/bin/sh
# Runs the checks CI runs. Needs cargo-deny.
set -eu

cd "$(dirname "$0")/.."

cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
RUSTDOCFLAGS='-D warnings' cargo doc --workspace --no-deps --locked
cargo deny --locked check
# The fuzz crate has its own lock file, which a new dependency of
# motif-core leaves out of date.
cargo metadata --manifest-path fuzz/Cargo.toml --format-version 1 --locked >/dev/null
