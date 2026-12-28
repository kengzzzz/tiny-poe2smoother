#!/bin/bash
# Requires Apple Silicon, Command Line Tools, Python 3 and Rosetta for x86_64.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ "$(uname -m)" == arm64 ]] || { echo "Apple Silicon required." >&2; exit 2; }
/usr/bin/arch -x86_64 /usr/bin/true
for arch in arm64 x86_64; do
    macos/build_ooz_smoke.sh "$arch"
    xcrun clang++ -arch "$arch" -std=c++17 -O2 -Wno-deprecated-declarations \
        macos/verify_bundle.cpp "build/macos-smoke/libooz-$arch.dylib" \
        -o "build/macos-smoke/verify-$arch"
done
/usr/bin/python3 macos/verify_ooz.py
/usr/bin/python3 macos/compare_codecs.py "$@"
