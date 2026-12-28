#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
arch="${1:-$(uname -m)}"
case "$arch" in arm64|x86_64) ;; *) echo "Unsupported arch: $arch" >&2; exit 2;; esac
output="build/macos-smoke/libooz-$arch.dylib"
mkdir -p "$(dirname "$output")"
opt=-O2
if [[ "$arch" == arm64 ]]; then opt=-O0; fi
xcrun clang++ -arch "$arch" -std=c++17 "$opt" -fno-slp-vectorize -fno-vectorize -fno-strict-aliasing \
  -DOOZ_DYNAMIC -DOOZ_BUILD_DLL=1 -DNDEBUG -Ivendor/ooz -Ivendor/sse2neon \
  -dynamiclib vendor/ooz/*.cpp -o "$output"
file "$output"
