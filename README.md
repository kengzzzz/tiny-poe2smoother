# tiny-poe2smoother

tiny-poe2smoother is a desktop app that turns down visual and sound effects in Path of Exile 2. It cuts visual clutter and may improve performance. It only changes local game files, and it makes a backup before applying changes.

![tiny-poe2smoother demo](assets/readme-demo.gif)

## Features

Pick a preset or choose settings yourself. Settings are grouped by what you want, and the search box finds any of them by name. Settings with options let you keep the parts you like.

| Group | Settings |
| --- | --- |
| See clearly | No fog, rain, clouds, or weather particles. No dark edges, blur, glow, or chill and low life filters. Brighter dark areas. No Delirium fog. No corpses |
| Fewer effects | Fewer skill and monster effects. No MTX effects, which also covers some unique item visuals |
| More FPS | No shadows, fewer lighting extras, no particles, and a mode that hides the world but keeps the UI |
| Map and camera | Camera zoom (1.2× to 2.4×), minimap reveal with custom colors, monster and object icons on the minimap, no Atlas fog |
| Items and UI | Colored mod text, shorter Alt tooltips (English client), always visible health bars, loading screens without area art |
| Sound | Mute effect sounds, or only skill or monster sounds |

Also:

- Clarity, Balanced, and Performance presets. Picking one shows what it turned on, with Undo.
- An effects list to keep chosen skills and monsters looking original.
- An MTX list to choose which MTX to keep. Search by name or effect file, for example `twister`.
- A mod colors list for mod text on waystones, items, and tablets. Search supports `fire|cold`, `"quoted phrases"`, and `!monster`.
- Finds Steam and standalone installs, and remembers your settings.
- Makes a backup before patching.

## Trust and privacy

- No telemetry, no analytics, and no auto-updater. The app makes no network calls and sends no data anywhere.
- [GitHub Actions](.github/workflows/release.yml) builds every release from tagged source, and published releases are [immutable on GitHub](https://github.com/kengzzzz/tiny-poe2smoother/releases).

## Download

Get the latest Windows executable or Linux archive from the [releases page](https://github.com/kengzzzz/tiny-poe2smoother/releases).

### Windows

1. Run `poe2smoother-windows-x86_64.exe`.
2. If Windows SmartScreen warns about an unknown app, choose **More info**, then **Run anyway**.

### Linux

1. Extract `poe2smoother-linux-x86_64.tar.gz`.
2. Run `./poe2smoother`.

If the file lost its executable permission, run `chmod +x poe2smoother` first.

### Arch Linux

Install the prebuilt [`tiny-poe2smoother-bin`](https://aur.archlinux.org/packages/tiny-poe2smoother-bin) package from the AUR:

```sh
paru -S tiny-poe2smoother-bin
```

Then run `poe2smoother`.

## Usage

1. Close Path of Exile 2.
2. Let the app find the game folder, or pick it with **Browse**.
3. Pick a preset, or check settings in the groups on the left. Use **Effects to keep**, **MTX to keep**, or **Mod colors** for finer control.
4. Click **Apply** and confirm.
5. To change settings later, change them and click **Apply** again. Click **Restore** (if it is available) before you update or verify the game.

## Safety notes

- Apply and Restore are blocked while Path of Exile 2 is running. Only one app window can apply or restore at a time.
- The backup lives in `tiny-poe2smoother/poe2.bak` under your local app data folder.
- If the game crashes or won't start, click **Restore** (if it is available). Then verify the game files in Steam, or on the standalone client run `PackCheck.exe` in the game folder, then start the launcher and let it finish. The standalone launcher alone doesn't repair game files.
- If another tool changed the game files, Apply and Restore stay off. Repair the game files as in the line above, then close the game and reopen the app. After a repair, **Restore** only cleans up an old backup.
- If a game update changes the bundle layout, the app may refuse to patch until tiny-poe2smoother is updated.
- Gears hides the loading video. On Steam the app renames the video file, and on the standalone client it changes the video's entry in Content.ggpk. **Restore**, or Apply with Gears unchecked, brings it back.

## How it works

The app edits the game's bundle files in place and saves the original data to a backup. **Restore** puts it back. Gears also hides the loading video, as described in Safety notes.

## Build from source

```sh
cargo build --release
```

Run `cargo run --release` to start the GUI from source. The Rust version is pinned in [rust-toolchain.toml](rust-toolchain.toml), and rustup installs it for you.

Linux builds need the GTK3, XCB, and Wayland development libraries. The [Dockerfile](Dockerfile) can also cross-compile for Windows and Linux.

## Credits

The GUI embeds the [Inter](https://github.com/rsms/inter) typeface and one icon from [Noto Emoji](https://github.com/googlefonts/noto-emoji), both under the [SIL Open Font License 1.1](assets/fonts/OFL.txt).

Oodle-compatible compression and decompression comes from [Powzix's ooz](https://github.com/powzix/ooz) (GPL-3). See [vendor/ooz/ATTRIBUTION](vendor/ooz/ATTRIBUTION).
