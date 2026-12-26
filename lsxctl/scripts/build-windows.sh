#!/bin/sh
# Cross-compile lsxctl for Windows x64 on this box (no mingw gcc installed; Zig is the linker).
set -e
export PATH="$HOME/.local/bin:$HOME/.cargo/bin:$PATH"
cd "$(dirname "$0")/.."
cargo test --quiet
cargo build --release --target x86_64-pc-windows-gnu -p lsxctl
mkdir -p dist
cp target/x86_64-pc-windows-gnu/release/lsxctl.exe dist/lsxctl-0.1.0-windows-x64.exe
ls -l dist/lsxctl-0.1.0-windows-x64.exe
