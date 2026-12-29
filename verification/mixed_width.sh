#!/usr/bin/env bash
set -euo pipefail
target=armv5te-unknown-linux-musleabi
export CARGO_TARGET_ARMV5TE_UNKNOWN_LINUX_MUSLEABI_LINKER=rust-lld
export CARGO_TARGET_ARMV5TE_UNKNOWN_LINUX_MUSLEABI_RUNNER="qemu-arm -cpu arm926"
cargo test --locked --target "$target" --lib runtime::
cargo build --locked --example mixed_width
cargo build --locked --target "$target" --example mixed_width
root="${CARGO_TARGET_DIR:-target}"
timeout 90 "$root/debug/examples/mixed_width" "$root/$target/debug/examples/mixed_width"
echo 'PASS: eight isolated HTTP actor requests across ARM32 and AMD64'
