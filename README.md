# tiny-poe2smoother

A desktop app that turns down visual and sound effects in Path of Exile 2. It cuts visual clutter and may improve performance. It only edits local game files, and **Restore** puts them back.

![tiny-poe2smoother demo](assets/readme-demo.gif)

## Download

Get the latest release from the [releases page](https://github.com/kengzzzz/tiny-poe2smoother/releases). It works with Steam and the standalone client. See what changed in the [changelog](CHANGELOG.md).

On Windows, run `poe2smoother-windows-x86_64.exe`. If SmartScreen warns about an unknown app, choose **More info**, then **Run anyway**.

<details>
<summary>Linux and Arch Linux</summary>

Extract `poe2smoother-linux-x86_64.tar.gz` and run `./poe2smoother`. If the file lost its executable permission, run `chmod +x poe2smoother` first.

On Arch Linux, install the prebuilt [`tiny-poe2smoother-bin`](https://aur.archlinux.org/packages/tiny-poe2smoother-bin) package from the AUR, then run `poe2smoother`:

```sh
paru -S tiny-poe2smoother-bin
```

</details>

<details>
<summary>macOS on Apple Silicon (experimental)</summary>

There is no download for macOS. For the native standalone client, build the app from the source code of a release with the [macOS build and installation guide](macos/README.md). The build script creates `build/Tiny PoE2 Smoother.app`. If detection fails, choose **Change** and select `~/Library/Application Support/Path of Exile 2`, the folder containing `Content.ggpk`.

</details>

## Use it

1. Close Path of Exile 2.
2. Let the app find the game folder, or pick it with **Change**.
3. Pick a preset or check settings, then click **Apply**.

To change settings later, change them and click **Apply** again. To undo everything, click **Restore**.

## What it changes

- **See clearly**: no fog, weather, screen filters, or corpses, and brighter dark areas.
- **Fewer effects**: fewer skill and monster effects and no MTX effects, with lists of what to keep.
- **More FPS**: no shadows, particles, or lighting extras, and a mode that hides the world but keeps the UI.
- **Map and camera**: farther zoom, minimap reveal with custom colors, monster and object markers, highlighted Atlas nodes, and no Atlas fog.
- **Items and UI**: colored mod text, shorter mod lines, always visible health bars, and loading screens without art.
- **Sound**: mute effect sounds, or only skill or monster sounds.

Start from the Clarity, Balanced, or Performance preset, or pick settings yourself. The search box finds any setting by name, and hovering a setting explains it.

## Privacy and backups

- The app makes no network calls. No telemetry, no analytics, and no auto-updater.
- [GitHub Actions](.github/workflows/release.yml) builds every release from tagged source, and published releases are [immutable on GitHub](https://github.com/kengzzzz/tiny-poe2smoother/releases).
- It backs up the original game data before it changes anything.
- Apply and Restore are blocked while the game is running.

<details>
<summary>If something goes wrong</summary>

1. Click **Restore**.
2. If the game still has problems, verify the game files in Steam, or on the standalone client run `PackCheck.exe` in the game folder (on native macOS, use [PackCheck](macos/README.md#repair)), then start the launcher and let it finish.
3. If it still doesn't work, [open an issue](https://github.com/kengzzzz/tiny-poe2smoother/issues/new/choose).

The backup lives in `tiny-poe2smoother/poe2.bak` under your local app data folder.

</details>

<details>
<summary>Build from source</summary>

```sh
cargo build --release
```

Run `cargo run --release` to start the app from source. The Rust version is pinned in [rust-toolchain.toml](rust-toolchain.toml), and rustup installs it for you. Linux builds need the GTK3, XCB, and Wayland development libraries. The [Dockerfile](Dockerfile) can also cross-compile for Windows and Linux.

</details>

## Feedback

Bug reports and feature requests are welcome. [Open an issue](https://github.com/kengzzzz/tiny-poe2smoother/issues/new/choose).

## Credits

The GUI embeds the [Inter](https://github.com/rsms/inter) typeface and one icon from [Noto Emoji](https://github.com/googlefonts/noto-emoji), both under the [SIL Open Font License 1.1](assets/fonts/OFL.txt). Oodle-compatible compression and decompression comes from [Powzix's ooz](https://github.com/powzix/ooz) (GPL-3). See [vendor/ooz/ATTRIBUTION](vendor/ooz/ATTRIBUTION).

On Apple Silicon, ooz uses [sse2neon](vendor/sse2neon/ATTRIBUTION) under the [MIT license](vendor/sse2neon/LICENSE).
