# macOS on Apple Silicon

The native standalone Path of Exile 2 client from the official DMG is the tested configuration. Steam and Wine discovery are experimental. This tool modifies local game data. Review the [game terms](https://www.pathofexile.com/legal/terms-of-use-and-privacy-policy) before use.

## Build and install

Build from a release, not from `main`. A published release never changes, but `main` can hold unfinished work. Versions up to 0.12.0 do not support macOS.

Install Xcode Command Line Tools, Git and rustup. Replace `vX.Y.Z` with the newest version on the [releases page](https://github.com/kengzzzz/tiny-poe2smoother/releases), then run

```sh
git clone --depth 1 --branch vX.Y.Z https://github.com/kengzzzz/tiny-poe2smoother.git
cd tiny-poe2smoother
rustup toolchain install 1.99.1 --profile minimal --component clippy,rustfmt
./macos/build_app.sh
```

The script runs the tests, builds the app and checks its ad-hoc signature. It does not require the game. The deployment target is macOS 13.0. Earlier Apple Silicon systems have not been tested individually.

Move `build/Tiny PoE2 Smoother.app` to **Applications** and open it. The app has no Developer ID signature or Apple notarization. If macOS blocks a trusted copy because it cannot verify the developer, dismiss the warning and go to **System Settings → Privacy & Security → Open Anyway**. Follow [Apple’s instructions](https://support.apple.com/en-us/102445). Do not override malware or damaged-app warnings.

Close the game and launcher. Confirm the selected folder contains `Content.ggpk` before using **Apply** or **Restore**. The default location is `~/Library/Application Support/Path of Exile 2`. See the [usage guide](../README.md#use-it) and [backup instructions](../README.md#privacy-and-backups).

## Repair

Try **Restore** first. If the native standalone installation still needs repair, close the game and launcher. In Finder, select **Show Package Contents** on the game app, open `Contents/MacOS` and run `PackCheck`. Let it finish before starting the official launcher. Allow the launcher to finish repairs, then close it before reopening the smoother.

## Verification

After building, run `./target/release/macos-check` with the game and launcher closed. Supply the game data directory as the first argument for a custom installation. If you set `CARGO_TARGET_DIR`, use that directory instead of `target`. This check reads and parses the index without applying a patch.

The standalone client was tested manually on Apple Silicon. Launch, Apply and Restore were confirmed on game version 1.0.1, and Restore gave back the original file byte for byte. Intel Mac GUI, Steam and Wine remain unverified.

### Codec checks

Apple Clang 21 produced divergent index bytes with ARM64 ooz at `-O2`. Keep the ARM64 codec at `-O0` with vectorization, strict aliasing and LTO disabled. This workaround applies to the C++ codec. Rust still uses its release profile.

`cargo test --locked --lib decode_x86_` checks fixed Mermaid and Leviathan blocks against known output without game data. The Leviathan case catches an ARM64 Clang optimization bug that the Mermaid case misses.

After compiler or codec changes, install Rosetta and Python 3, close the game and launcher, and run

```sh
./macos/compare_codecs.sh --all-bundles
```

Use `--game-dir PATH` for a custom installation. The script compares SHA-256 digests of the decoded index and up to six sample bundles across ARM64 and x86_64. It reads the archive without writing to it and checks its size and modification time. The sample does not cover the whole archive.

## Packaging

The [macOS workflow](../.github/workflows/macos.yml) tests the app on Apple Silicon. Manual runs can select macOS 26 or 15. Successful non-PR runs retain the app archive, source archive and checksums for 14 days. They do not publish a release.

When distributing a build, include the license notices in `Contents/Resources/Licenses` and make the corresponding source available. See [ooz](../vendor/ooz/ATTRIBUTION), [its license](../vendor/ooz/COPYING) and [sse2neon](../vendor/sse2neon/ATTRIBUTION).
