# Scoped archive sessions

Trusted Linux x86-64 preview for straight-line archive_store calls. Keep
this feature out of tenant builds. Only the host can choose the checker,
grant, worker paths and approved digest. Use a private build directory.

Build the checker from the matching atto-source.llvm checkout.

```sh
(cd "$LLVM" && c++ -std=c++17 -Isrc/main/cpp native-deps/session-check.cpp -o session-check)
export ATTO_SESSION_CHECKER="$LLVM/session-check"
cargo build --locked --features native-session-v1 --bin attoc-rust
ln -s target/debug/attoc-rust driver
./driver --native-session-v1 regular archive_store session_blocking "$HASH" "$SOURCE" > guest.s &&
  cc guest.s "$LLVM/native-deps/launch.c" -o guest
```

Use absolute paths for LLVM and the .atto source. Run the linked program
in a private directory with arguments
`regular archive_store session_blocking HASH MANAGER MANIFEST HELPER STORE LENGTH`.
Supply exactly LENGTH bytes on stdin followed by EOF (0 through 1048576).
An interrupted write may have committed. Do not automatically replay it.
See atto-platform-conformance/native-session-v1 for live SQLite tests.
