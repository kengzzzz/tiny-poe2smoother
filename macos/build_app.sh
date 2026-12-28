#!/bin/bash
# Build and test the native application without applying any game-file changes.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ "$(uname -s)" != Darwin ]]; then
    echo "This script requires macOS." >&2; exit 2
fi
export PATH="$HOME/.cargo/bin:$PATH"
# Homebrew rustup can have an installed toolchain without Cargo proxy symlinks.
if command -v rustup >/dev/null; then
    if cargo_path="$(rustup which --toolchain 1.99.1 cargo 2>/dev/null)"; then
        export PATH="$(dirname "$cargo_path"):$PATH"
    fi
fi
if ! command -v cargo >/dev/null; then
    echo "Rust is required. Install rustup from https://rustup.rs or brew install rustup." >&2
    echo "The repository pins Rust 1.99.1; install it with rustup toolchain install 1.99.1." >&2
    exit 2
fi
xcrun --find clang++ >/dev/null
export OOZ_LTO=none
export MACOSX_DEPLOYMENT_TARGET=13.0
# The exact codec flags in build.rs are mandatory for the ARM64 workaround.
# External compiler flag overrides can invalidate the verified decoder behavior.
unset CFLAGS CXXFLAGS CC CXX
arch="$(uname -m)"
case "$arch" in arm64|x86_64) ;; *) echo "Unsupported arch: $arch" >&2; exit 2;; esac
target_dir="${CARGO_TARGET_DIR:-target}"
cargo test --locked
cargo build --locked --release --bin tiny-poe2smoother --bin macos-check
if [[ "${1:-}" == "--check-game" ]]; then
    "$target_dir/release/macos-check"
fi
app="build/Tiny PoE2 Smoother.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
install -m 755 "$target_dir/release/tiny-poe2smoother" "$app/Contents/MacOS/tiny-poe2smoother"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>tiny-poe2smoother</string>
<key>CFBundleIdentifier</key><string>local.tiny-poe2smoother</string>
<key>CFBundleName</key><string>Tiny PoE2 Smoother</string>
<key>CFBundleDisplayName</key><string>Tiny PoE2 Smoother</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>CFBundleIconFile</key><string>AppIcon.icns</string>
<key>LSMinimumSystemVersion</key><string>13.0</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
iconset="build/AppIcon.iconset"
mkdir -p "$iconset"
for size in 16 32 128 256 512; do
    sips -z "$size" "$size" assets/icons/app-icon.png --out "$iconset/icon_${size}x${size}.png" >/dev/null
    double=$((size*2))
    sips -z "$double" "$double" assets/icons/app-icon.png --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
# iconutil may fail inside a restricted build environment even with valid PNGs.
if ! iconutil -c icns "$iconset" -o "$app/Contents/Resources/AppIcon.icns"; then
    /usr/bin/python3 macos/create_icns.py "$iconset" "$app/Contents/Resources/AppIcon.icns"
fi
# Preserve third-party and original project license notices in every app bundle.
licenses="$app/Contents/Resources/Licenses"
mkdir -p "$licenses"
install -m 644 LICENSE "$licenses/Project-MIT.txt"
install -m 644 assets/fonts/OFL.txt "$licenses/Fonts-OFL.txt"
install -m 644 vendor/ooz/COPYING "$licenses/ooz-GPL-3.0.txt"
install -m 644 vendor/ooz/ATTRIBUTION "$licenses/ooz-ATTRIBUTION.txt"
install -m 644 vendor/sse2neon/LICENSE "$licenses/sse2neon-MIT.txt"
install -m 644 vendor/sse2neon/ATTRIBUTION "$licenses/sse2neon-ATTRIBUTION.txt"

codesign --force --sign - "$app"
codesign --verify --strict "$app"
file "$app/Contents/MacOS/tiny-poe2smoother"
printf 'Built: %s/%s\n' "$PWD" "$app"
