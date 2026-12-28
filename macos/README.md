# macOS on Apple Silicon

This has been tested with the native standalone Path of Exile 2 client from the official DMG. Finding Steam and Wine installs is experimental. The app changes local game data, so read the [game terms](https://www.pathofexile.com/legal/terms-of-use-and-privacy-policy) before you use it.

## Build and install

Build from a release, not from `main`. A published release never changes, but `main` can hold unfinished work. Versions up to 0.12.0 do not support macOS.

You need Xcode Command Line Tools, Git and rustup. Replace `vX.Y.Z` with the newest version on the [releases page](https://github.com/kengzzzz/tiny-poe2smoother/releases), then run:

```sh
git clone --depth 1 --branch vX.Y.Z https://github.com/kengzzzz/tiny-poe2smoother.git
cd tiny-poe2smoother
rustup toolchain install 1.99.1 --profile minimal --component clippy,rustfmt
./macos/build_app.sh
```

The script runs the tests, builds the app and checks its ad-hoc signature. It works without the game installed. The app targets macOS 13.0. Earlier Apple Silicon systems have not been tested one by one.

Move `build/Tiny PoE2 Smoother.app` to **Applications** and open it. The app has no Developer ID signature and is not notarized by Apple, so macOS may block it and say it can't verify the developer. If you trust your copy, close the warning and go to **System Settings → Privacy & Security → Open Anyway**. Apple has [instructions](https://support.apple.com/en-us/102445) for this. Don't bypass a warning about malware or a damaged app.

Before you click **Apply** or **Restore**, close the game and the launcher, and check that the selected folder contains `Content.ggpk`. The default folder is `~/Library/Application Support/Path of Exile 2`. The main README explains [how to use the app](../README.md#use-it) and [how backups work](../README.md#privacy-and-backups).

## Repair

Try **Restore** first. If the standalone client still needs a repair:

1. Close the game and the launcher.
2. In Finder, choose **Show Package Contents** on the game app, open `Contents/MacOS` and run `PackCheck`. Let it finish.
3. Start the official launcher and let it finish its repairs, then close it.
4. Open the smoother again.

## Verification

After building, close the game and the launcher and run `./target/release/macos-check`. It reads and parses the game index and does not apply a patch. If your game data is in another folder, pass that folder as the first argument. If you set `CARGO_TARGET_DIR`, use that folder instead of `target`.

Launch, Apply and Restore were tested by hand on Apple Silicon with the standalone client, on game version 1.0.1. Restore gave back the original file byte for byte. The GUI on Intel Macs, Steam and Wine are still untested.

### Codec checks

At `-O2`, Apple Clang 21 builds an ARM64 ooz that decodes the game index to different bytes. Keep the ARM64 codec at `-O0`, with vectorization, strict aliasing and LTO off. This only applies to the C++ codec. Rust still uses its release profile.

`cargo test --locked --lib decode_x86_` decodes fixed Mermaid and Leviathan blocks and compares them with known output. It needs no game data. The Leviathan block catches an ARM64 Clang optimization bug that the Mermaid block misses.

After a compiler or codec change, install Rosetta and Python 3, close the game and the launcher, then run:

```sh
./macos/compare_codecs.sh --all-bundles
```

If your game is in another folder, add `--game-dir PATH`. The script decodes the index and up to six sample bundles on ARM64 and x86_64 and compares their SHA-256 digests. It only reads the archive, and it fails if the archive's size or modification time changes while it runs. The sample does not cover the whole archive.

## Packaging

The [macOS workflow](../.github/workflows/macos.yml) tests the app on Apple Silicon. When you start it by hand, you can choose macOS 26 or 15. Successful runs outside pull requests keep the app archive, the source archive and their checksums for 14 days. They do not publish a release.

If you share a build, include the license notices from `Contents/Resources/Licenses` and make the matching source available. See [ooz](../vendor/ooz/ATTRIBUTION), [its license](../vendor/ooz/COPYING) and [sse2neon](../vendor/sse2neon/ATTRIBUTION).
