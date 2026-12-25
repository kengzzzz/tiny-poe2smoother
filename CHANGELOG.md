# Changelog

## Unreleased

### Changes
- New in Map and camera: "Highlight Atlas nodes". It fills the nodes you pick with a bright color, so they stand out on the Atlas. Player hideouts, Grand Mirrors, Immured Fury and Overrun by the Abyssal start checked. Open "Atlas nodes" to search the full list and pick the color.
- The objects you can mark on the minimap now have their own list with a search box. Open "Objects to mark" from the setting or from the sidebar. Your choices and icons stay the same.
- "Mark objects on the minimap" can now mark Vaal beacons, the ones you energise to open the way to Atziri's Temple. They have their own Vaal beacons option. It starts checked, so if you use object markers, beacons get one the next time you click Apply. The marker goes away once the beacon is energised.
- "Mark objects on the minimap" can now mark boss rooms, with a large red icon that goes away once the boss dies. In maps it marks the checkpoint at the boss, which used to look like any other checkpoint. That marker stays after the kill. If you turn Boss rooms off, that checkpoint has no marker.
- "Mark objects on the minimap" can now mark landmarks and secret rooms, until you find them. Landmarks starts unchecked, because it gives secrets away.
- "Mark objects on the minimap" now shows boss rooms, checkpoints, waypoints, exits, supply chests, some breaches and landmarks from the moment you enter an area, however far away they are. Doors that can be closed, a few secrets and all other objects, like shrines, rituals and Vaal beacons, still show once you get close.
- Checkpoints, waypoints, exits and supply chests have larger default icons that are easier to see from far away, and checkpoints are now a cyan square. If you already use the app, your icons stay as they are. You can change them under "Objects to mark".
- "Zoom out farther" now goes up to 2.8×. It used to stop at 2.4×, which is still the default. The farther you zoom out, the more monsters appear on screen as they load, most of all at the sides of an ultrawide monitor.
- The app now shows "Changes not applied" next to the buttons when you changed something after your last Apply.
- The Balanced and Performance presets now also mark monsters and objects on the minimap. If you use one of them, your settings stay as they are and the preset shows as Custom. Pick it again to get the icons.
- "Objects to mark" now has a "Whole map" tag on the objects you can see from far away.
- Descriptions and messages are shorter and easier to read.

### Fixes
- "Remove fog and weather" no longer adds thick grey fog in some areas and hideouts. This happened with Screen fog checked and Ground particles unchecked, as in the Clarity preset. Click Apply again to get rid of it.
- Mod colors: mods that are already colored in your game now show their normal text. Before, the list showed color codes instead of part of the sentence.
- List windows no longer shift when you first open them, and settings line up with their buttons.

## 0.11.0 - 2026-12-18

### Changes
- New in Items and UI: "Hide loading screen art". Loading screens show black in place of the area picture. Check Tip, Area name, or Gears to hide the tip, the area name, or the spinning gears too. With all three checked, the screen stays fully black while loading. Loading takes as long as before.
- New in See clearly: "Remove corpses". Dead monsters vanish right after they die and show again if they get back up. Unique monsters and minions keep their bodies.
- "Mark objects on the minimap" can now mark the supply chests of the Conquerors of Wraeclast league. They have their own Supply chests option, separate from Strongboxes. It starts checked, so if you use object markers, supply chests get one the next time you click Apply. The marker goes away once the chest is opened.
- To change settings, change them and click Apply. You no longer need to click Restore first.

### Fixes
- Mark objects on the minimap: more exits and portals get a marker, along with a waypoint, a Breach stabiliser and the shards in the Simulacrum that had none. The return portal in the Seething Chyme gets its marker only once the portal appears.
- The app now notices when another tool changed the game files and shows how to repair them. Before, it could show the wrong status, and Restore could bring back outdated game files.
- Standalone client: patches now stay applied when the game starts. On game version 1.0 the launcher undid them.
- Standalone client: when a game update removes part of a patch, the app now says so and shows how to fix it.

## 0.10.0 - 2026-12-15

### Changes
- New in Map and camera: "Mark monsters on the minimap". It puts an icon on normal, magic, rare, or unique monsters near you. Pick each icon's size, color, and shape. Rare and unique start checked.
- New in Map and camera: "Mark objects on the minimap". It puts an icon on checkpoints, waypoints, exits, essences, strongboxes, shrines, breaches, abyss cracks and pits, expedition remnants, delirium shards, ritual altars, and quest objects near you. Pick a size, color, and shape for each kind. A marker goes away once its object is used, and quest objects only show while the quest needs them.
- The Apply confirmation is shorter. It counts your settings per group, and hovering a group lists them.

## 0.9.0 - 2026-12-11

### Changes
- New layout. Settings are grouped by what you want: See clearly, Fewer effects, More FPS, Map and camera, Items and UI, and Sound. The search box in the sidebar finds any setting, even by its old name.
- Clearer names, like "Remove fog and weather" for Atmosphere and "Hide the world" for Black screen.
- Lighting is split in two. "Brighten dark areas" is under See clearly, and the rest is "Remove lighting extras" under More FPS.
- Effects to keep, MTX to keep, and Mod colors open from the sidebar at any time. In the effects and MTX lists a checked box now means keep. Your saved choices stay the same.
- Picking a preset says how many settings it turned on and marks them, with Undo.
- The game folder moved to the header. Click Change to pick another.
- Lighting: the Sun & moon option is now called "Brighten dark areas". It never turned the sun off. It uses the game's default sun, which makes dark areas like Clearfell Encampment brighter.
- Bloom, now called Glow, moved to Remove screen filters and now removes bloom in every area. Before, it only did something in a few hideouts and login screens. Your saved setup still removes bloom if it did before, and leaves it if it didn't. If you used Bloom without screen filters, Remove screen filters is now on with only Glow checked.
- Minimap: walls have a brightness slider in place of opacity, and the wall color button shows the color with that brightness.

### Fixes
- Minimap: unexplored areas no longer turn blue when Reveal is set around 50%.
- Minimap: setting walls or floor to 0% no longer forgets their color.
- The copy button in color pickers is no longer blank.
- Copy and paste now work with other apps, so you can paste a game folder path.
- Ctrl and + no longer zoom the window, which pushed buttons off screen.

## 0.8.1 - 2026-11-09

### Changes
- The effects editor stays smooth when many effects are unchecked.
- Only one app window can Apply or Restore at a time.

### Fixes
- Standalone client: Restore no longer breaks the game when the game files changed after Apply, for example after PackCheck or another mod tool. It asks you to run PackCheck and start the game instead.
- Standalone client: Restore and Apply no longer cut off game data that the launcher or another tool added after a failed Apply.
- An Apply that fails now cleans up after itself and no longer leaves an old backup behind.
- Restore now clears a backup that was cut short, for example by a full disk, instead of failing.
- Standalone client: Apply no longer keeps an old patch file around that could make patched files unreadable after the game data changed.
- Standalone client: the app now notices when the launcher repairs the game files, instead of still showing "Backup missing".
- Standalone client: "Backup missing" now tells you to run PackCheck and start the game. The launcher alone can't repair it.
- The effects editor no longer runs off the screen when the game isn't found or the window is small.
- The effects summary on the main screen now updates right away when you switch to another game folder.

## 0.8.0 - 2026-11-03

Choose which MTX effects to remove.

### New
- MTX editor: click "Edit MTX…" on the MTX effects patch to choose which effects to remove and which to keep. Everything is still removed by default.
- Search the MTX list by name or by effect file. For example, `twister` finds The Taming.

### Changes
- A kept MTX effect also keeps the files it uses, even with Effects or Particles on.
- Skills and monsters kept in the effects editor now also keep any MTX files they use.
- MTX effects: the description now says it also removes some unique item visuals. This was already the case.
- Uses much less memory and starts up to three times faster on slow PCs, even right after a game update.
- Apply, Restore, and the effect editors also use much less memory.
- Uses less disk space.

### Fixes
- Standalone client: Restore no longer says "No backup found" after it worked.
- Memory no longer keeps growing each time you click Apply.
- Apply and Restore no longer refuse to run when a browser, editor, script, or Path of Exile 1 is open.

## 0.7.0 - 2026-10-27

A redesigned window, profiles, and new patches.

### New
- A new window layout with patches grouped into categories.
- Profiles: Clarity, Balanced, and Performance replace the old presets. Picking one replaces your selection.
- Screen filters: turns off vignette, depth of field, and the desaturation filter for chill and low life.
- Compact mod lines: shortens the affix and tier lines on Alt tooltips. English client only.
- Minimap: adjustable reveal strength, and floor and wall colors.
- A new app icon, also shown for the Windows `.exe` in Explorer and on shortcuts.

### Changes
- Atmosphere: Fog, Rain, Clouds, and Env particles are now one patch. Saved selections move over on their own.
- MTX effects: town portals stay visible by default. Turn on "Include town portals" to strip them too.
- Color mods: waystone mods with hidden item rarity are green, and uncolored waystone mods now have a color. Click "Reset to defaults" in the color editor to get the new colors.
- The window opens shorter and fits small screens. Apply stays visible on 1280x800 and on 1080p at 150% scale.

### Fixes
- Apply and Restore are safer. A crash, a full disk, or a failed Apply no longer leaves the game files broken, and Restore can always clean up.
- With two installs, applying to one no longer deletes the other's backup.
- Apply and Restore no longer say the game is running when the app sits inside the game folder.
- Belts are no longer colored by mistake.
- The path box and buttons no longer turn white in light mode.
- If the window can't open, a message now says why.
- Errors show in the footer and include the cause, for example a full disk.
- Windows: Steam outside Program Files is found, and very long install paths work.
- Linux: restored files keep their original permissions.
