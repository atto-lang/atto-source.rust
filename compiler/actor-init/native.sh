#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
d=compiler/actor-init
node "$d/check.mjs"
cargo build --locked --lib
build_dir=${CARGO_TARGET_DIR:-target}/debug
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
echo '{"seed":"40"}' >"$tmp/inputs.json"
node "$d/compile.mjs" "$d/snapshot.atto" "$tmp/snapshot.rs"
node "$d/compile.mjs" "$d/restart.atto" "$tmp/restart.rs" "$tmp/inputs.json"
for name in snapshot restart; do
    rustc --edition=2021 --extern "atto_rust=$build_dir/libatto_rust.rlib" -L "dependency=$build_dir/deps" "$tmp/$name.rs" -o "$tmp/$name"
done
test "$("$tmp/snapshot")" = '42|49'
test "$(printf '4\n0\n2\n3\n1\n' | "$tmp/restart")" = $'44\n46\n49\n50'
echo 'Checked native scalar startup and committed recovery'
