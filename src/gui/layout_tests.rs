//! Whole-window layout checks at the real window sizes, read from the accessibility tree.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};

use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable, by};
use tiny_poe2smoother::app::{AppStatus, PatchState, repair_steps};
use tiny_poe2smoother::install::InstallLayout;
use tiny_poe2smoother::patches::{
    AtlasNode, EffectLevel, EffectSkillCatalogEntry, IconColor, IconShape, IconSize, MarkerIcon,
    MinimapStyle, MtxCatalogEntry, ObjectIconStyle, ObjectKind, PatchId, all_patches,
};

use super::settings::{GROUPS, group_index};
use super::theme;
use crate::applied::AppliedSettings;
use crate::{
    DEFAULT_INNER_SIZE, GuiApp, MIN_INNER_SIZE, MessageKind, TaskResult, atlas_catalog_rows,
    effect_skill_catalog_rows, mtx_catalog_rows,
};

/// A folder that doesn't exist. A list load started by a click then fails at once, instead of
/// searching this machine for a real install.
const NO_GAME: &str = "missing-game-folder";
const MIN: [f32; 2] = MIN_INNER_SIZE;
const DEFAULT: [f32; 2] = DEFAULT_INNER_SIZE;
const LARGE: [f32; 2] = [1280.0, 900.0];

fn app() -> GuiApp {
    let dir = Some(PathBuf::from(NO_GAME));
    GuiApp {
        initialized: true,
        window_fitted: true,
        game_dir_input: NO_GAME.to_string(),
        stat_catalog_dir: dir.clone(),
        effect_catalog_dir: dir.clone(),
        other_catalog_dir: dir.clone(),
        monster_catalog_dir: dir,
        status: Some(AppStatus {
            game_dir: PathBuf::from(NO_GAME),
            index_path: PathBuf::new(),
            index_display_path: String::new(),
            install_layout: InstallLayout::ContentGgpk,
            indexed_paths: 0,
            backup_path: PathBuf::new(),
            has_backup: false,
            patch_state: PatchState::Clean,
            backup_owner: None,
            mtx_catalog: Vec::new(),
            atlas_nodes: Ok(Vec::new()),
        }),
        ..GuiApp::default()
    }
}

/// Lists normally load from game files, so tests that need them start with these.
fn loaded_effect_lists(app: &mut GuiApp) {
    app.effect_catalog = Some(Vec::new());
    app.other_catalog = Some(Vec::new());
    app.monster_catalog = Some(Vec::new());
}

fn harness(app: GuiApp, [width, height]: [f32; 2]) -> Harness<'static, GuiApp> {
    let mut harness = Harness::builder()
        .with_size(egui::vec2(width, height))
        .with_accessibility_check(false)
        .build_eframe(move |cc| {
            theme::install_fonts(&cc.egui_ctx);
            theme::install_style(&cc.egui_ctx);
            app
        });
    harness.run_steps(6);
    harness
}

fn rect(harness: &Harness<'_, GuiApp>, label: &str) -> egui::Rect {
    harness.get_by_label(label).rect()
}

/// The sidebar search comes first, so the last text field is the open dialog's.
fn dialog_search(harness: &Harness<'_, GuiApp>) -> egui::Rect {
    harness
        .get_all_by_role(Role::TextInput)
        .last()
        .expect("a dialog search field")
        .rect()
}

fn same(a: f32, b: f32) -> bool {
    (a - b).abs() < 1.0
}

#[test]
fn the_sidebar_fits_at_the_default_size() {
    let width = |size| rect(&harness(app(), size), "Atlas nodes").width();
    // A scroll bar takes its room from the items.
    assert!(same(width(DEFAULT), width(LARGE)));
    assert!(
        width(MIN) < width(LARGE),
        "too short a window still scrolls"
    );
}

#[test]
fn the_footer_says_when_changes_are_not_applied() {
    const HINT: &str = "Changes not applied";
    for size in [MIN, DEFAULT] {
        let mut page = app();
        page.status.as_mut().unwrap().patch_state = PatchState::Patched;
        page.applied = Some(AppliedSettings::of(&page));
        page.set_message("It worked.", MessageKind::Success);
        let mut harness = harness(page, size);
        assert!(harness.query_by_label(HINT).is_none());
        assert!(harness.query_by_label("It worked.").is_some());

        harness.state_mut().selected_patches.insert(PatchId::Shadow);
        harness.run_steps(4);
        let hint = rect(&harness, HINT);
        let restore = rect(&harness, "Restore");
        assert!(hint.right() < restore.left());
        assert!(same(hint.center().y, restore.center().y));
        assert!(harness.query_by_label("It worked.").is_none());

        harness
            .state_mut()
            .set_message("It broke.", MessageKind::Error);
        harness.run_steps(4);
        assert!(rect(&harness, "It broke.").right() < hint.left());

        harness
            .state_mut()
            .selected_patches
            .remove(&PatchId::Shadow);
        harness.run_steps(4);
        assert!(harness.query_by_label(HINT).is_none());
    }
}

#[test]
fn a_setting_and_its_list_button_share_a_line() {
    for (group, title, button) in [
        (
            "fewer-effects",
            "Reduce skill and monster effects",
            "Effects to keep",
        ),
        ("fewer-effects", "Remove MTX effects", "MTX to keep"),
        (
            "map-camera",
            "Mark objects on the minimap",
            "Objects to mark",
        ),
        ("map-camera", "Highlight Atlas nodes", "Atlas nodes"),
        ("items-ui", "Color mod text", "Mod colors"),
    ] {
        let page = GuiApp {
            active_group: group_index(group).unwrap(),
            ..app()
        };
        let harness = harness(page, LARGE);
        let title = rect(&harness, title);
        let button = harness
            .query_all_by_label(button)
            .map(|node| node.rect())
            .max_by(|a, b| a.left().total_cmp(&b.left()))
            .unwrap();
        assert!(button.left() > title.right(), "{group}");
        assert!(same(title.center().y, button.center().y), "{group}");
    }
}

#[test]
fn list_dialogs_open_in_their_final_place() {
    let open: [fn(&mut GuiApp); 5] = [
        |app| app.show_object_list = true,
        |app| app.open_atlas_list(),
        |app| app.show_mtx_editor = true,
        |app| app.show_color_editor = true,
        |app| app.show_effects_editor = true,
    ];
    for (index, open) in open.into_iter().enumerate() {
        for size in [MIN, DEFAULT] {
            let mut page = app();
            loaded_effect_lists(&mut page);
            page.stat_catalog = Some(Vec::new());
            let mut harness = harness(page, size);
            open(harness.state_mut());
            let mut tops = Vec::new();
            for _ in 0..8 {
                harness.step();
                tops.extend(
                    harness
                        .query_by_label("Close")
                        .map(|node| node.rect().top()),
                );
            }
            assert!(tops.len() >= 6, "dialog {index} opens");
            assert!(
                tops.iter().all(|&top| same(top, tops[0])),
                "dialog {index}: {tops:?}"
            );
        }
    }
}

#[test]
fn nothing_runs_past_the_right_edge_at_min_size() {
    let mut cases = Vec::new();
    for (index, group) in GROUPS.iter().enumerate() {
        let all_on = GuiApp {
            active_group: index,
            editing_folder: true,
            selected_patches: all_patches().iter().map(|patch| patch.id).collect(),
            ..app()
        };
        cases.push((format!("group {index}, everything on"), all_on));
        for preset in [1, 2] {
            let mut picked = GuiApp {
                active_group: index,
                ..app()
            };
            picked.apply_preset(preset);
            cases.push((format!("group {index}, preset {preset}"), picked));
        }
        // Every option marked as changed by the preset, so each carries a dot.
        let mut marked = GuiApp {
            active_group: index,
            ..app()
        };
        marked.apply_preset(1);
        if let Some(change) = marked.preset_change.as_mut() {
            change.changes.options_on = group
                .settings
                .iter()
                .flat_map(|setting| {
                    setting
                        .sub_options()
                        .map(|option| (setting.patch, option.key))
                })
                .collect();
        }
        cases.push((format!("group {index}, all marked"), marked));
    }
    cases.push((
        "search".to_string(),
        GuiApp {
            settings_search: "e".to_string(),
            ..app()
        },
    ));
    cases.push((
        "no install".to_string(),
        GuiApp {
            status: None,
            ..app()
        },
    ));
    cases.push((
        "another tool".to_string(),
        in_state(PatchState::ForeignEdit),
    ));
    cases.push((
        "damaged patch".to_string(),
        in_state(PatchState::PatchDamaged),
    ));

    cases.push((
        "missing install".to_string(),
        missing_install(&long_folder(), Confirm::None),
    ));

    cases.push(("object list".to_string(), object_icons_open()));
    cases.push(("atlas list".to_string(), atlas_open()));

    let right = f64::from(MIN[0]) + 0.5;
    let mut overflow = Vec::new();
    for (name, case) in cases {
        let harness = harness(case, MIN);
        for node in harness.query_all(
            by().predicate(move |node| node.bounding_box().is_some_and(|bounds| bounds.x1 > right)),
        ) {
            overflow.push(format!("{name}: {node:?}"));
        }
    }
    assert!(overflow.is_empty(), "{overflow:#?}");
}

#[test]
fn sidebar_scrolls_lists_clear_of_the_preset_picker_at_min_size() {
    let mut harness = harness(
        GuiApp {
            editing_folder: true,
            ..app()
        },
        MIN,
    );
    harness.get_by_label("Mod colors").scroll_to_me();
    harness.run_steps(6);
    assert!(rect(&harness, "Mod colors").bottom() <= rect(&harness, "Preset").top());
    harness.get_by_label("Mod colors").click();
    harness.run_steps(4);
    assert!(harness.state().show_color_editor);
}

fn mtx_rows(app: &mut GuiApp) {
    let entries: Vec<_> = (0..60)
        .map(|index| MtxCatalogEntry {
            folder: format!("mtx/folder{index}"),
            display: format!("Effect {index}"),
            context: "Skill".to_string(),
            file_words: String::new(),
        })
        .collect();
    app.mtx_catalog = mtx_catalog_rows(&entries);
    if let Some(status) = app.status.as_mut() {
        status.mtx_catalog = entries;
    }
}

/// Opening with the patch off shows a Turn on banner. After Turn on, and after a reopen, the
/// dialog must sit where it does when opened with the patch already on.
fn assert_turn_on_keeps_the_frame(patch: PatchId, open: fn(&mut GuiApp), close: fn(&mut GuiApp)) {
    let start = |on: bool| {
        let mut app = app();
        loaded_effect_lists(&mut app);
        mtx_rows(&mut app);
        if on {
            app.selected_patches.insert(patch);
        } else {
            app.selected_patches.remove(&patch);
        }
        open(&mut app);
        app
    };
    let frame = |harness: &Harness<'_, GuiApp>| {
        (dialog_search(harness).top(), rect(harness, "Close").top())
    };
    let opened_on = frame(&harness(start(true), DEFAULT));

    let mut harness = harness(start(false), DEFAULT);
    harness.get_by_label("Turn on").click();
    harness.run_steps(8);
    assert!(harness.state().selected_patches.contains(&patch));
    let after = frame(&harness);
    close(harness.state_mut());
    harness.run_steps(4);
    open(harness.state_mut());
    harness.run_steps(8);
    let reopened = frame(&harness);

    for (when, (search_top, close_top)) in [("after Turn on", after), ("after reopen", reopened)] {
        assert!(
            same(search_top, opened_on.0) && same(close_top, opened_on.1),
            "{patch:?} {when}: search and Close at {search_top} and {close_top}, opened on at {opened_on:?}"
        );
    }
}

#[test]
fn list_dialogs_keep_their_frame_after_turn_on() {
    assert_turn_on_keeps_the_frame(
        PatchId::MtxSoft,
        |app| app.show_mtx_editor = true,
        |app| app.show_mtx_editor = false,
    );
    assert_turn_on_keeps_the_frame(
        PatchId::ColorMods,
        |app| app.show_color_editor = true,
        |app| app.show_color_editor = false,
    );
    assert_turn_on_keeps_the_frame(
        PatchId::Effects,
        |app| app.show_effects_editor = true,
        |app| app.show_effects_editor = false,
    );
    assert_turn_on_keeps_the_frame(
        PatchId::ObjectIcons,
        |app| app.show_object_list = true,
        |app| app.show_object_list = false,
    );
    assert_turn_on_keeps_the_frame(
        PatchId::AtlasNodes,
        |app| app.show_atlas_list = true,
        |app| app.show_atlas_list = false,
    );
}

#[test]
fn apply_confirm_shrinks_after_a_long_title_list() {
    let short = |app: &mut GuiApp| {
        app.selected_patches = std::iter::once(PatchId::Camera).collect();
        app.confirm_apply = true;
    };
    let gap = |harness: &Harness<'_, GuiApp>| {
        rect(harness, "Cancel").top() - rect(harness, "The game files are backed up first.").top()
    };
    let mut fresh = app();
    short(&mut fresh);
    let fresh_gap = gap(&harness(fresh, DEFAULT));

    let mut harness = harness(
        GuiApp {
            selected_patches: all_patches().iter().map(|patch| patch.id).collect(),
            confirm_apply: true,
            ..app()
        },
        DEFAULT,
    );
    assert!(gap(&harness) > fresh_gap);
    harness.get_by_label("Cancel").click();
    harness.run_steps(4);
    short(harness.state_mut());
    harness.run_steps(8);
    assert!(
        same(gap(&harness), fresh_gap),
        "{} against {fresh_gap}",
        gap(&harness)
    );
}

#[test]
fn apply_confirm_lists_a_group_on_hover() {
    let mut harness = harness(
        GuiApp {
            selected_patches: [PatchId::Camera, PatchId::Minimap, PatchId::Atmosphere]
                .into_iter()
                .collect(),
            confirm_apply: true,
            ..app()
        },
        DEFAULT,
    );
    harness.get_by_label("Apply 3 settings?");
    assert!(harness.query_by_label("Zoom out farther").is_none());
    let row = harness.get(by().label_contains("Map and camera, 2: Zoom out farther"));
    row.hover();
    harness.run_steps(40);
    harness.get_by_label("Zoom out farther");
    harness.get_by_label("Reveal the minimap");
}

#[test]
fn apply_confirm_rows_show_every_group_to_keyboard_and_screen_readers() {
    let mut harness = harness(
        GuiApp {
            selected_patches: all_patches().iter().map(|patch| patch.id).collect(),
            confirm_apply: true,
            ..app()
        },
        MIN,
    );
    harness.get_by_label("Apply 22 settings?");
    for (title, count, first) in [
        ("See clearly", 5, "Remove fog and weather"),
        ("Fewer effects", 2, "Reduce skill and monster effects"),
        ("More FPS", 4, "Remove shadows"),
        ("Map and camera", 6, "Zoom out farther"),
        ("Items and UI", 4, "Color mod text"),
        ("Sound", 1, "Mute all effect sounds"),
    ] {
        harness.get(by().label_contains(&format!("{title}, {count}: {first}")));
    }
    harness
        .get(by().label_contains("Map and camera, 6: Zoom out farther, Reveal the minimap"))
        .focus();
    harness.run_steps(4);
    harness.get_by_label("Mark objects on the minimap");
    harness.get_by_label("Remove Atlas fog");
    harness.get_by_label("Highlight Atlas nodes");
}

fn in_state(patch_state: PatchState) -> GuiApp {
    let mut app = app();
    app.status.as_mut().unwrap().patch_state = patch_state;
    app
}

#[test]
fn apply_replaces_the_current_patch() {
    let footer = harness(in_state(PatchState::Patched), DEFAULT);
    assert!(!footer.get_by_label("Apply").accesskit_node().is_disabled());

    let confirm = harness(
        GuiApp {
            confirm_apply: true,
            ..in_state(PatchState::Patched)
        },
        DEFAULT,
    );
    confirm.get_by_label("This replaces the current patch.");
    assert!(
        confirm
            .query_by_label("The game files are backed up first.")
            .is_none()
    );
}

#[test]
fn apply_waits_for_a_repair_when_the_backup_is_missing() {
    for layout in [InstallLayout::ContentGgpk, InstallLayout::LooseBundles] {
        let hint = repair_steps(layout);
        let mut app = in_state(PatchState::PatchedMissingBackup);
        app.status.as_mut().unwrap().install_layout = layout;
        let mut harness = harness(app, DEFAULT);
        harness.get_by_label("Backup missing");
        let banner = format!("Patched, but the backup is missing. {hint}");
        harness.get(by().label(&banner).role(Role::Label));
        assert!(harness.get_by_label("Apply").accesskit_node().is_disabled());
        assert!(harness.query_by_label(hint).is_none());
        harness.get_by_label("Apply").hover();
        harness.run_steps(40);
        harness.get_by_label(hint);
    }
}

#[test]
fn a_damaged_patch_offers_restore_and_apply() {
    let mut footer = harness(in_state(PatchState::PatchDamaged), DEFAULT);
    footer.get_by_label("Patch damaged");
    let steps = repair_steps(InstallLayout::ContentGgpk);
    let banner = format!(
        "Part of the patch is missing. Click Restore. If that fails, follow these steps. {steps}"
    );
    footer.get(by().label(&banner).role(Role::Label));
    assert!(!footer.get_by_label("Apply").accesskit_node().is_disabled());
    assert!(
        !footer
            .get_by_label("Restore")
            .accesskit_node()
            .is_disabled()
    );

    footer.get_by_label("Apply").click();
    footer.run_steps(4);
    footer.get_by_label("This replaces the current patch.");
}

#[test]
fn another_tool_blocks_apply_and_restore() {
    for layout in [InstallLayout::ContentGgpk, InstallLayout::LooseBundles] {
        let hint = repair_steps(layout);
        let state = || {
            let mut app = in_state(PatchState::ForeignEdit);
            app.status.as_mut().unwrap().install_layout = layout;
            app
        };
        let mut footer = harness(state(), DEFAULT);
        footer.get_by_label("Other tool");
        let banner = format!("Another tool changed the game files. {hint}");
        footer.get(by().label(&banner).role(Role::Label));
        assert!(footer.get_by_label("Apply").accesskit_node().is_disabled());
        assert!(
            footer
                .get_by_label("Restore")
                .accesskit_node()
                .is_disabled()
        );
        assert!(footer.query_by_label(hint).is_none());
        footer.get_by_label("Apply").hover();
        footer.run_steps(40);
        footer.get_by_label(hint);

        let mut footer = harness(state(), DEFAULT);
        footer.get_by_label("Restore").hover();
        footer.run_steps(40);
        footer.get_by_label(hint);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Confirm {
    None,
    Apply,
    Restore,
}

const BACKUP_LOSS: &str = "This deletes the backup for the folder below, so the game there can only be repaired, not restored. If the folder is on a drive, cancel and connect the drive first.";
const VERBATIM_FOLDER: &str = r"\\?\E:\Games\Path of Exile 2";
const SHOWN_FOLDER: &str = r"E:\Games\Path of Exile 2";

fn long_folder() -> String {
    format!("/run/media/player/{}/Path of Exile 2", "Games".repeat(200))
}

/// The fake work never touches a real backup. Its error says which folder it may forget.
fn confirming(mut app: GuiApp, confirm: Confirm) -> GuiApp {
    app.confirm_apply = confirm == Confirm::Apply;
    app.confirm_restore = confirm == Confirm::Restore;
    app.applier = |request| anyhow::bail!("{:?}", request.forget_backup_of);
    app.restorer = |_, forget_backup_of| anyhow::bail!("{forget_backup_of:?}");
    app
}

fn missing_install(folder: &str, confirm: Confirm) -> GuiApp {
    let mut app = in_state(PatchState::MissingInstallBackup);
    app.status.as_mut().unwrap().backup_owner = Some(PathBuf::from(folder));
    app.selected_patches = all_patches().iter().map(|patch| patch.id).collect();
    confirming(app, confirm)
}

fn sent_consent(page: &mut Harness<'_, GuiApp>) -> String {
    let result = page
        .state_mut()
        .task
        .take()
        .expect("the click should start the work")
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    match result {
        TaskResult::Apply { result, .. } => result.map(drop),
        TaskResult::Restore { result, .. } => result.map(drop),
        TaskResult::Status(_) => unreachable!(),
    }
    .unwrap_err()
}

#[test]
fn a_missing_install_is_named_and_keeps_apply_and_restore() {
    for size in [MIN, DEFAULT] {
        let page = harness(missing_install(VERBATIM_FOLDER, Confirm::None), size);
        page.get_by_label("Other install missing");
        let notice = format!(
            "The backup belongs to {SHOWN_FOLDER}, which is missing right now. If it is on a drive, connect the drive."
        );
        page.get(by().label(&notice).role(Role::Label));
        for button in ["Apply", "Restore"] {
            assert!(!page.get_by_label(button).accesskit_node().is_disabled());
        }
    }
}

#[test]
fn confirming_sends_the_missing_folder_the_dialog_shows() {
    for (open, confirm) in [
        ("Apply", "Delete backup and apply"),
        ("Restore", "Delete backup"),
    ] {
        let mut page = harness(missing_install(VERBATIM_FOLDER, Confirm::None), DEFAULT);
        page.get_by_label(open).click();
        page.run_steps(4);
        page.get_by_label(BACKUP_LOSS);
        page.get_by_label(SHOWN_FOLDER);
        for untrue in [
            "This undoes every change the app made to the game.",
            "Restore original files?",
            "The game files are backed up first.",
        ] {
            assert!(page.query_by_label(untrue).is_none(), "{open}: {untrue}");
        }

        page.get_by_label(confirm).click();
        page.run_steps(1);
        assert_eq!(
            sent_consent(&mut page),
            format!("{:?}", Some(VERBATIM_FOLDER))
        );
    }
}

#[test]
fn cancel_keeps_the_backup_of_a_missing_install() {
    for confirm in [Confirm::Apply, Confirm::Restore] {
        let mut page = harness(missing_install(VERBATIM_FOLDER, confirm), DEFAULT);
        page.get_by_label(BACKUP_LOSS);
        page.get_by_label("Cancel").click();
        page.run_steps(4);
        assert!(page.query_by_label(BACKUP_LOSS).is_none());
        let app = page.state();
        assert!(!app.confirm_apply && !app.confirm_restore && app.task.is_none());
        let status = app.status.as_ref().unwrap();
        assert_eq!(status.patch_state, PatchState::MissingInstallBackup);
        assert_eq!(status.backup_owner, Some(PathBuf::from(VERBATIM_FOLDER)));
    }
}

#[test]
fn other_states_ask_as_before_and_send_no_folder() {
    for state in [
        PatchState::Patched,
        PatchState::PatchDamaged,
        PatchState::StaleBackup,
    ] {
        for (confirm, button) in [(Confirm::Apply, "Apply"), (Confirm::Restore, "Restore")] {
            let mut page = harness(confirming(in_state(state), confirm), DEFAULT);
            assert!(page.query_by_label(BACKUP_LOSS).is_none());
            if confirm == Confirm::Restore {
                page.get_by_label("Restore original files?");
                page.get_by_label("This undoes every change the app made to the game.");
            }
            page.get_all_by_label(button).last().unwrap().click();
            page.run_steps(1);
            assert_eq!(sent_consent(&mut page), "None", "{state:?} {button}");
        }
    }
}

#[test]
fn a_long_missing_folder_keeps_the_dialog_inside_the_smallest_window() {
    let window = egui::Rect::from_min_size(egui::Pos2::ZERO, MIN.into());
    let folder = long_folder();
    for (confirm, heading, button) in [
        (
            Confirm::Apply,
            "Apply 22 settings?",
            "Delete backup and apply",
        ),
        (Confirm::Restore, "Delete the backup?", "Delete backup"),
    ] {
        let mut page = harness(missing_install(&folder, confirm), MIN);
        let path = by().label(&folder).role(Role::Label);
        let shown = page.get(path).rect();
        assert!(shown.width() <= 400.5, "{shown:?}");
        for rect in [
            rect(&page, heading),
            rect(&page, BACKUP_LOSS),
            shown,
            rect(&page, button),
            rect(&page, "Cancel"),
        ] {
            assert!(window.shrink(20.0).contains_rect(rect), "{rect:?}");
        }
        assert!(shown.bottom() < rect(&page, button).top());

        page.get(by().label(&folder).role(Role::Label)).hover();
        page.run_steps(40);
        assert_eq!(page.get_all_by_label(&folder).count(), 2);
    }
}

#[test]
fn color_search_keeps_the_search_box_still() {
    let mut harness = harness(
        GuiApp {
            show_color_editor: true,
            ..app()
        },
        DEFAULT,
    );
    let start = dialog_search(&harness).top();
    for search in ["speed", "zzzz"] {
        harness.state_mut().color_search = search.to_string();
        harness.run_steps(8);
        assert!(
            same(dialog_search(&harness).top(), start),
            "after {search:?}"
        );
    }
}

#[test]
fn effects_search_keeps_the_search_box_still_while_reducing_waits() {
    let mut app = GuiApp {
        show_effects_editor: true,
        effect_catalog: Some(effect_skill_catalog_rows(vec![
            EffectSkillCatalogEntry {
                active_skill_id: "fireball".to_string(),
                display: "Fireball".to_string(),
                action_type: "Fireball".to_string(),
                folders: vec!["spells/fireball".to_string()],
            },
            EffectSkillCatalogEntry {
                active_skill_id: "torch".to_string(),
                display: "Torch".to_string(),
                action_type: "Torch".to_string(),
                folders: vec!["misc/torch".to_string()],
            },
        ])),
        other_catalog_error: Some("could not read".to_string()),
        ..app()
    };
    app.effect_overrides
        .insert("spells".to_string(), EffectLevel::Full);
    let mut harness = harness(app, DEFAULT);
    assert!(
        harness
            .query_by_label("Some effects can't be reduced until both lists are loaded.")
            .is_some()
    );
    let start = dialog_search(&harness).top();
    harness.state_mut().effects_search = "torch".to_string();
    harness.run_steps(8);
    assert!(
        harness
            .query_by_label("Some effects can't be reduced until both lists are loaded.")
            .is_none()
    );
    assert!(same(dialog_search(&harness).top(), start));
}

#[test]
fn effects_tabs_stay_put_while_a_list_loads_or_fails() {
    let mut moved = Vec::new();
    for size in [MIN, DEFAULT, LARGE] {
        let mut loading = GuiApp {
            show_effects_editor: true,
            ..app()
        };
        loaded_effect_lists(&mut loading);
        loading.monster_catalog = None;
        let (_sender, receiver) = mpsc::channel();
        loading.monster_catalog_task = Some(receiver);

        let mut failed = GuiApp {
            show_effects_editor: true,
            ..app()
        };
        loaded_effect_lists(&mut failed);
        failed.other_catalog = None;
        failed.other_catalog_error = Some("could not read".to_string());
        failed
            .effect_overrides
            .insert("spells".to_string(), EffectLevel::Full);

        for (name, case) in [("loading", loading), ("failed", failed)] {
            let mut harness = harness(case, size);
            let start = rect(&harness, "Skills").top();
            for tab in ["Monsters", "Skills", "Shared effects", "Skills"] {
                harness.get_by_label(tab).click();
                harness.run_steps(8);
                let top = rect(&harness, "Skills").top();
                if !same(top, start) {
                    moved.push(format!("{name} at {size:?}, {tab}: {start} to {top}"));
                }
            }
        }
    }
    assert!(moved.is_empty(), "{moved:#?}");
}

#[test]
fn preset_popup_ignores_picks_while_busy() {
    let mut harness = harness(app(), DEFAULT);
    let before = harness.state().active_profile();
    harness.get_by_role(Role::ComboBox).click();
    harness.run_steps(4);
    let (_sender, receiver) = mpsc::channel();
    harness.state_mut().task = Some(receiver);
    harness.run_steps(4);
    harness.get_by_label("Performance").click();
    harness.run_steps(4);
    assert_eq!(harness.state().active_profile(), before);
}

#[test]
fn marked_option_says_why_on_hover() {
    let mut app = GuiApp {
        active_group: 0,
        ..app()
    };
    app.apply_preset(1);
    let mut harness = harness(app, MIN);
    harness.get_by_label("Embers and souls").hover();
    harness.run_steps(30);
    assert!(harness.query_by_label("Turned on by the preset").is_some());
}

fn minimap_open(edge: [f32; 4]) -> GuiApp {
    let mut app = GuiApp {
        active_group: GROUPS
            .iter()
            .position(|group| group.key == "map-camera")
            .expect("map group"),
        ..app()
    };
    app.selected_patches.insert(PatchId::Minimap);
    app.minimap.edge = edge;
    app
}

#[test]
fn drawing_the_minimap_keeps_saved_colors() {
    let walkable = [0.2, 0.4, 1.0, 0.0];
    for (edge, brightness) in [
        ([1.0, 0.5, 0.0, 0.0], "0%"),
        ([0.2, 0.6, 1.0, 0.37], "444%"),
    ] {
        let mut app = minimap_open(edge);
        app.minimap.walkable = walkable;
        let harness = harness(app, MIN);
        assert_eq!(harness.state().minimap.edge, edge);
        assert_eq!(harness.state().minimap.walkable, walkable);
        assert!(harness.query_by_label("Wall color").is_some());
        assert!(harness.query_by_label(brightness).is_some(), "{brightness}");
    }
}

/// The harness panics on a glyph no installed font has.
#[test]
fn minimap_color_pickers_draw_every_glyph() {
    for button in ["Color", "Wall color"] {
        let mut harness = harness(minimap_open(MinimapStyle::DEFAULT.edge), DEFAULT);
        harness.get_by_label(button).click();
        harness.run_steps(4);
        assert!(harness.query_by_label("\u{1F4CB}").is_some(), "{button}");
    }
}

#[test]
fn minimap_reset_stays_put_while_wall_brightness_changes() {
    let lefts: Vec<f32> = [0.0, 0.003, 0.03, 0.1, 0.37, 1.0]
        .into_iter()
        .map(|alpha| {
            rect(
                &harness(minimap_open([1.0, 0.216, 0.0, alpha]), MIN),
                "Reset",
            )
            .left()
        })
        .collect();
    assert!(lefts.iter().all(|&left| same(left, lefts[0])), "{lefts:?}");
}

#[test]
fn opening_minimap_pickers_keeps_saved_colors() {
    let gray = [0.12345, 0.12345, 0.12345, 0.4];
    for button in ["Color", "Wall color"] {
        let mut app = minimap_open(gray);
        app.minimap.walkable = gray;
        let mut harness = harness(app, DEFAULT);
        harness.get_by_label(button).click();
        harness.run_steps(4);
        harness.key_press(egui::Key::Escape);
        harness.run_steps(4);
        assert_eq!(harness.state().minimap.walkable, gray, "{button}");
        assert_eq!(harness.state().minimap.edge, gray, "{button}");
    }
}

#[test]
fn arrow_keys_step_a_wall_brightness_above_the_slider_range() {
    let mut harness = harness(minimap_open([1.0, 1.0, 1.0, 0.37]), DEFAULT);
    harness
        .get_all_by_role(Role::Slider)
        .last()
        .expect("wall brightness slider")
        .focus();
    harness.run_steps(2);
    harness.key_press(egui::Key::ArrowRight);
    harness.run_steps(2);
    assert!(harness.query_by_label("445%").is_some());
}

#[test]
fn minimap_pickers_close_when_the_patch_turns_off() {
    for button in ["Color", "Wall color"] {
        let mut harness = harness(minimap_open(MinimapStyle::DEFAULT.edge), DEFAULT);
        harness.get_by_label(button).click();
        harness.run_steps(4);
        assert!(harness.query_by_label("\u{1F4CB}").is_some(), "{button}");
        harness
            .state_mut()
            .selected_patches
            .remove(&PatchId::Minimap);
        harness.run_steps(4);
        assert!(harness.query_by_label("\u{1F4CB}").is_none(), "{button}");
    }
}

fn monster_icons_open() -> GuiApp {
    let mut app = GuiApp {
        active_group: GROUPS
            .iter()
            .position(|group| group.key == "map-camera")
            .expect("map group"),
        ..app()
    };
    app.selected_patches.insert(PatchId::MonsterIcons);
    app
}

fn inside(rect: egui::Rect, [width, height]: [f32; 2]) -> bool {
    rect.left() >= 0.0 && rect.top() >= 0.0 && rect.right() <= width && rect.bottom() <= height
}

#[test]
fn monster_icon_picker_edits_the_style_and_fits_the_window() {
    let mut harness = harness(monster_icons_open(), MIN);
    harness.get_by_label("Rare icon").click();
    harness.run_steps(4);
    for label in ["Large", "Purple", "Upside-down house"] {
        let rect = rect(&harness, label);
        assert!(inside(rect, MIN), "{label} at {rect:?}");
    }
    harness.get_by_label("Kite").click();
    harness.run_steps(2);
    harness.get_by_label("Cyan").click();
    harness.run_steps(2);
    let rare = harness.state().monster_icons.rare;
    assert_eq!((rare.shape, rare.color), (IconShape::Kite, IconColor::Cyan));
    assert!(
        harness.query_by_label("Kite").is_some(),
        "picker stays open"
    );
}

#[test]
fn icon_size_is_one_control_as_wide_as_the_shape_grid() {
    let mut harness = harness(monster_icons_open(), DEFAULT);
    harness.get_by_label("Rare icon").click();
    harness.run_steps(4);
    let (small, medium, large) = (
        rect(&harness, "Small"),
        rect(&harness, "Medium"),
        rect(&harness, "Large"),
    );
    let (circle, triangle) = (rect(&harness, "Circle"), rect(&harness, "Triangle"));
    assert!(
        (small.left() - circle.left()).abs() < 0.5,
        "{small:?} {circle:?}"
    );
    assert!(
        (large.right() - triangle.right()).abs() < 0.5,
        "{large:?} {triangle:?}"
    );
    assert!(
        (small.right() - medium.left()).abs() < 0.5 && (medium.right() - large.left()).abs() < 0.5
    );
    assert!((small.width() - large.width()).abs() < 0.5);

    harness.get_by_label("Small").click();
    harness.run_steps(2);
    assert_eq!(harness.state().monster_icons.rare.size, IconSize::Small);
    assert!(
        harness.query_by_label("Kite").is_some(),
        "picker stays open"
    );
}

/// The game only draws its own monster and object icons right next to the player.
#[test]
fn no_picker_offers_the_game_icon() {
    for (state, button) in [
        (monster_icons_open(), "Rare icon"),
        (monster_icons_open(), "Unique icon"),
        (object_icons_open(), "Ritual icon"),
        (object_icons_open(), "Checkpoints icon"),
    ] {
        let mut harness = harness(state, DEFAULT);
        harness.get_by_label(button).click();
        harness.run_steps(4);
        assert!(harness.query_by_label("Kite").is_some(), "{button}");
        assert!(harness.query_by_label("Game icon").is_none(), "{button}");
    }
}

#[test]
fn monster_icon_picker_closes_when_the_patch_turns_off() {
    let mut harness = harness(monster_icons_open(), DEFAULT);
    harness.get_by_label("Unique icon").click();
    harness.run_steps(4);
    assert!(harness.query_by_label("Kite").is_some());
    harness
        .state_mut()
        .selected_patches
        .remove(&PatchId::MonsterIcons);
    harness.run_steps(4);
    assert!(harness.query_by_label("Kite").is_none());
}

fn object_icons_open() -> GuiApp {
    let mut app = monster_icons_open();
    app.selected_patches.insert(PatchId::ObjectIcons);
    app.show_object_list = true;
    app
}

#[test]
fn each_object_icon_button_edits_only_its_own_kind() {
    for (kind, button) in [
        (ObjectKind::Checkpoints, "Checkpoints icon"),
        (ObjectKind::Waypoints, "Waypoints icon"),
        (ObjectKind::Exits, "Exits icon"),
        (ObjectKind::Essences, "Essences icon"),
        (ObjectKind::Strongboxes, "Strongboxes icon"),
        (ObjectKind::Shrines, "Shrines icon"),
        (ObjectKind::Breaches, "Breaches icon"),
        (ObjectKind::Abyss, "Abyss icon"),
        (ObjectKind::Expedition, "Expedition icon"),
        (ObjectKind::Delirium, "Delirium icon"),
        (ObjectKind::Ritual, "Ritual icon"),
        (ObjectKind::Supplies, "Supply chests icon"),
        (ObjectKind::VaalBeacons, "Vaal beacons icon"),
        (ObjectKind::BossRooms, "Boss rooms icon"),
        (ObjectKind::Landmarks, "Landmarks icon"),
        (ObjectKind::Quest, "Quest objects icon"),
    ] {
        let mut app = object_icons_open();
        app.objects_search = button.trim_end_matches(" icon").to_string();
        let mut harness = harness(app, DEFAULT);
        harness.get_by_label(button).click();
        harness.run_steps(4);
        let shape = if ObjectIconStyle::DEFAULT.get(kind).shape == IconShape::Moon {
            IconShape::Kite
        } else {
            IconShape::Moon
        };
        harness.get_by_label(shape.name()).click();
        harness.run_steps(2);
        let style = harness.state().object_icons;
        for other in ObjectKind::ALL {
            let expected = if other == kind {
                MarkerIcon {
                    shape,
                    ..*ObjectIconStyle::DEFAULT.get(other)
                }
            } else {
                *ObjectIconStyle::DEFAULT.get(other)
            };
            assert_eq!(*style.get(other), expected, "{button} changed {other:?}");
        }
    }
}

#[test]
fn object_icon_picker_closes_with_its_list() {
    let mut harness = harness(object_icons_open(), DEFAULT);
    harness.get_by_label("Ritual icon").click();
    harness.run_steps(4);
    assert!(harness.query_by_label("Kite").is_some());
    harness.state_mut().show_object_list = false;
    harness.run_steps(4);
    assert!(harness.query_by_label("Kite").is_none());
    harness.state_mut().show_object_list = true;
    harness.run_steps(4);
    assert!(harness.query_by_label("Ritual icon").is_some());
    assert!(harness.query_by_label("Kite").is_none());
}

#[test]
fn object_list_rows_line_up_and_fit_the_window() {
    for size in [MIN, DEFAULT] {
        let harness = harness(object_icons_open(), size);
        let first = rect(&harness, "Checkpoints icon");
        assert!(inside(first, size), "{first:?} in {size:?}");
        for label in ["Waypoints icon", "Strongboxes icon", "Delirium icon"] {
            let rect = rect(&harness, label);
            assert!(
                same(rect.left(), first.left()) && inside(rect, size),
                "{label} at {rect:?} in {size:?}"
            );
        }
        assert!(inside(rect(&harness, "Mark shown"), size));
    }
}

#[test]
fn object_list_descriptions_fit_beside_their_icon() {
    for size in [MIN, DEFAULT] {
        for option in tiny_poe2smoother::patches::patch_options(PatchId::ObjectIcons) {
            let mut app = object_icons_open();
            app.objects_search = option.label.to_string();
            let harness = harness(app, size);
            let text = rect(&harness, option.description);
            let icon = rect(&harness, &format!("{} icon", option.label));
            assert!(
                text.right() < icon.left() && text.height() < icon.height(),
                "{} {text:?} beside {icon:?} in {size:?}",
                option.label
            );
        }
    }
}

#[test]
fn object_list_searches_and_marks_what_it_shows() {
    let mut app = object_icons_open();
    app.objects_search = "temple".to_string();
    let mut harness = harness(app, DEFAULT);
    assert!(harness.query_by_label("Vaal beacons").is_some());
    assert!(harness.query_by_label("Shrines").is_none());
    let marked = |harness: &Harness<'_, GuiApp>, kind: ObjectKind| {
        harness
            .state()
            .options
            .enabled(PatchId::ObjectIcons, kind.key())
    };
    harness.get_by_label("Unmark shown").click();
    harness.run_steps(2);
    assert!(!marked(&harness, ObjectKind::VaalBeacons));
    assert!(marked(&harness, ObjectKind::Shrines));
    harness.get_by_label("Vaal beacons").click();
    harness.run_steps(2);
    assert!(marked(&harness, ObjectKind::VaalBeacons));

    harness.state_mut().objects_search.clear();
    harness.run_steps(2);
    harness.get_by_label("Unmark shown").click();
    harness.run_steps(2);
    assert!(
        !harness
            .state()
            .selected_patches
            .contains(&PatchId::ObjectIcons),
        "marking nothing turns the setting off"
    );
    assert!(harness.query_by_label("Turn on").is_some());
}

#[test]
fn both_map_lists_open_from_their_row_and_the_sidebar() {
    let open = |app: &GuiApp| (app.show_object_list, app.show_atlas_list);
    for (button, opened) in [
        ("Objects to mark", (true, false)),
        ("Atlas nodes", (false, true)),
    ] {
        for at in [0, 1] {
            let mut app = app();
            app.active_group = group_index("map-camera").unwrap();
            let mut harness = harness(app, LARGE);
            harness
                .get_all_by_label(button)
                .nth(at)
                .unwrap_or_else(|| panic!("{button} {at}"))
                .click();
            harness.run_steps(8);
            assert_eq!(open(harness.state()), opened, "{button} {at}");
            harness.get_by_label("Close").click();
            harness.run_steps(4);
            assert_eq!(open(harness.state()), (false, false), "{button} {at}");
        }
    }
}

fn atlas_open() -> GuiApp {
    let node = |id: &str, name: &str, also: &[&str]| AtlasNode {
        id: id.to_string(),
        name: name.to_string(),
        also: also.iter().map(|name| (*name).to_string()).collect(),
    };
    let mut app = app();
    app.selected_patches.insert(PatchId::AtlasNodes);
    app.show_atlas_list = true;
    app.atlas_catalog = atlas_catalog_rows(&[
        node("Breach", "Breach", &[]),
        node("DeliriumGigaMirror", "Grand Mirror", &[]),
        node("SanctifiedBoss", "Immured Fury", &[]),
        node(
            "ConquerorsKarui",
            "Karui Militia",
            &["Karui Scouts", "Karui Uprising", "Karui Invasion"],
        ),
        node("AbyssOverrun", "Overrun by the Abyssal", &[]),
        node("PlayerSubmittedHideout", "Player Hideout", &[]),
        node("FortressTower", "Precursor Tower", &[]),
    ]);
    app
}

#[test]
fn atlas_list_starts_with_the_default_nodes_and_fits_the_window() {
    for size in [MIN, DEFAULT] {
        let harness = harness(atlas_open(), size);
        assert!(harness.query_by_label("7 shown, 4 highlighted").is_some());
        for label in ["Precursor Tower", "Cyan", "Purple", "Highlight shown"] {
            let rect = rect(&harness, label);
            assert!(inside(rect, size), "{label} at {rect:?} in {size:?}");
        }
    }
}

#[test]
fn atlas_colors_sit_right_of_the_count() {
    for size in [MIN, DEFAULT] {
        let harness = harness(atlas_open(), size);
        let count = rect(&harness, "7 shown, 4 highlighted");
        let label = rect(&harness, "Color");
        let (first, last) = (rect(&harness, "Red"), rect(&harness, "Purple"));
        assert!(
            count.right() < label.left()
                && label.right() < first.left()
                && first.left() < last.left(),
            "{count:?} {label:?} {first:?} {last:?}"
        );
        assert!(same(last.right(), dialog_search(&harness).right()));
    }
}

#[test]
fn atlas_list_opens_with_picked_nodes_first_and_keeps_rows_in_place() {
    let mut app = atlas_open();
    app.open_atlas_list();
    let mut harness = harness(app, DEFAULT);
    let tops = |harness: &Harness<'_, GuiApp>| {
        [
            "Grand Mirror",
            "Immured Fury",
            "Overrun by the Abyssal",
            "Player Hideout",
            "Breach",
            "Karui Militia",
            "Precursor Tower",
        ]
        .map(|name| rect(harness, name).top())
    };
    let opened = tops(&harness);
    assert!(opened.is_sorted(), "{opened:?}");
    harness.get_by_label("Breach").click();
    harness.get_by_label("Grand Mirror").click();
    harness.run_steps(4);
    assert!(harness.state().atlas.nodes.contains("Breach"));
    assert_eq!(tops(&harness), opened);
}

#[test]
fn atlas_list_searches_shared_names_and_edits_only_what_it_shows() {
    let mut app = atlas_open();
    app.atlas_search = "scouts".to_string();
    let mut harness = harness(app, DEFAULT);
    assert!(harness.query_by_label("Breach").is_none());
    harness.get_by_label("Highlight shown").click();
    harness.run_steps(2);
    let nodes = &harness.state().atlas.nodes;
    assert!(nodes.contains("ConquerorsKarui") && !nodes.contains("Breach"));
    assert_eq!(nodes.len(), 5);

    harness.state_mut().atlas_search.clear();
    harness.run_steps(2);
    harness.get_by_label("Breach").click();
    harness.get_by_label("Yellow").click();
    harness.run_steps(2);
    assert!(harness.state().atlas.nodes.contains("Breach"));
    assert_eq!(harness.state().atlas.color, IconColor::Yellow);
    harness.get_by_label("Clear shown").click();
    harness.run_steps(2);
    assert!(harness.state().atlas.nodes.is_empty());
    assert!(
        harness
            .query_by_label("7 shown, none highlighted")
            .is_some()
    );
}

#[test]
fn atlas_list_says_when_the_game_list_is_unreadable() {
    let mut app = atlas_open();
    app.atlas_catalog.clear();
    app.atlas_error = Some("changed layout".to_string());
    let harness = harness(app, DEFAULT);
    assert!(
        harness
            .query_by_label("The list could not be read from this game version.")
            .is_some()
    );
}

#[test]
fn object_icon_picker_edits_the_style_and_fits_the_window() {
    let mut harness = harness(object_icons_open(), MIN);
    harness.get_by_label("Essences icon").click();
    harness.run_steps(4);
    for label in ["Large", "Purple", "Upside-down house"] {
        let rect = rect(&harness, label);
        assert!(inside(rect, MIN), "{label} at {rect:?}");
    }
    harness.get_by_label("Kite").click();
    harness.run_steps(2);
    let essences = harness.state().object_icons.essences;
    assert_eq!(essences.shape, IconShape::Kite);
    assert_eq!(
        harness.state().object_icons.waypoints,
        ObjectIconStyle::DEFAULT.waypoints
    );
}

/// One eframe update on a 1280x800 monitor. `Placed` adds the outer rect, and `Minimized`
/// is a logic-only update.
#[derive(Clone, Copy)]
enum Step {
    Frame(egui::Vec2, f32),
    TwoPasses(egui::Vec2, f32),
    Placed(egui::Vec2, egui::Rect),
    Maximized(egui::Vec2),
    Minimized,
}

/// Like egui-winit, it turns the window's pixels into points with the zoom from before the frame.
/// Returns the commands and whether eframe would draw another frame without input.
fn run_step(
    ctx: &egui::Context,
    app: &mut GuiApp,
    frame: &mut eframe::Frame,
    step: Step,
) -> (Vec<egui::ViewportCommand>, bool) {
    use eframe::App as _;
    let (window, scale, two_passes, outer) = match step {
        Step::Frame(window, scale) => (window, scale, false, None),
        Step::Maximized(window) => (window, 1.0, false, None),
        Step::TwoPasses(window, scale) => (window, scale, true, None),
        Step::Placed(window, outer) => (window, 1.0, false, Some(outer)),
        Step::Minimized => {
            let mut input = egui::RawInput::default();
            if let Some(viewport) = input.viewports.get_mut(&egui::ViewportId::ROOT) {
                viewport.monitor_size = Some(egui::vec2(1280.0, 800.0));
                viewport.minimized = Some(true);
            }
            let output = ctx.run_logic(&input, |ctx| app.logic(ctx, frame));
            return (
                output.viewport_commands.into_values().flatten().collect(),
                false,
            );
        }
    };
    let pixels_per_point = ctx.zoom_factor() * scale;
    let mut input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            window / pixels_per_point,
        )),
        ..Default::default()
    };
    if let Some(viewport) = input.viewports.get_mut(&egui::ViewportId::ROOT) {
        viewport.native_pixels_per_point = Some(scale);
        viewport.monitor_size = Some(egui::vec2(1280.0, 800.0) / pixels_per_point);
        viewport.maximized = Some(matches!(step, Step::Maximized(_)));
        viewport.outer_rect = outer.map(|outer| {
            egui::Rect::from_min_max(outer.min / pixels_per_point, outer.max / pixels_per_point)
        });
    }
    let requests = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&requests);
    ctx.set_request_repaint_callback(move |info| {
        if info.delay.is_zero() {
            sink.lock().unwrap().push(info.current_cumulative_pass_nr);
        }
    });
    let output = ctx.run_ui(input, |ui| {
        app.ui(ui, frame);
        if two_passes && ui.ctx().current_pass_index() == 0 {
            ui.ctx().request_discard("test");
        }
    });
    let commands = output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|viewport| viewport.commands.clone())
        .unwrap_or_default();
    output.drop_without_applying_deltas();
    // eframe drops a request made more than one pass before the current pass.
    let now = ctx.cumulative_pass_nr();
    let repaint = requests
        .lock()
        .unwrap()
        .iter()
        .any(|&pass| now == pass || now == pass + 1);
    (commands, repaint)
}

/// A size command with the step that sent it and the zoom egui-winit converts it with.
#[derive(Debug, PartialEq)]
enum Sized {
    Min(usize, egui::Vec2, u32),
    Inner(usize, egui::Vec2, u32),
    Outer(usize, egui::Pos2, u32),
}

fn size_commands(ctx: &egui::Context, app: &mut GuiApp, steps: &[Step]) -> Vec<Sized> {
    let mut frame = eframe::Frame::_new_kittest();
    let mut sized = Vec::new();
    for (index, &step) in steps.iter().enumerate() {
        for command in run_step(ctx, app, &mut frame, step).0 {
            let zoom = ctx.zoom_factor().to_bits();
            match command {
                egui::ViewportCommand::MinInnerSize(size) => {
                    sized.push(Sized::Min(index, size, zoom));
                }
                egui::ViewportCommand::InnerSize(size) => {
                    sized.push(Sized::Inner(index, size, zoom));
                }
                egui::ViewportCommand::OuterPosition(position) => {
                    sized.push(Sized::Outer(index, position, zoom));
                }
                _ => {}
            }
        }
        if !matches!(step, Step::Minimized) {
            let width = ctx.input(|input| input.viewport_rect().width());
            assert!(width < 2000.0, "step {index}: screen width {width}");
        }
    }
    sized
}

fn context_with_zoom(zoom: f32) -> egui::Context {
    let ctx = egui::Context::default();
    ctx.memory_mut(|memory| memory.options.zoom_factor = zoom);
    theme::install_fonts(&ctx);
    theme::install_style(&ctx);
    ctx
}

const TALL: egui::Vec2 = egui::vec2(980.0, 760.0);
const FITTED: egui::Vec2 = egui::vec2(980.0, 690.0);
const ONE: u32 = 0x3f80_0000;

fn unfitted() -> GuiApp {
    GuiApp {
        window_fitted: false,
        ..app()
    }
}

/// eframe creates the app before its first frame, unlike `Harness::build_eframe`.
#[test]
fn a_saved_zoom_resets_before_the_window_is_fitted() {
    for saved_zoom in [1.2, 0.7, 1.0] {
        let ctx = context_with_zoom(saved_zoom);
        let sized = size_commands(&ctx, &mut unfitted(), &[Step::Frame(TALL, 1.0); 5]);
        assert_eq!(ctx.zoom_factor().to_bits(), ONE);
        let expected = if saved_zoom > 1.1 || saved_zoom < 0.9 {
            vec![
                Sized::Min(1, MIN_INNER_SIZE.into(), ONE),
                Sized::Inner(2, FITTED, ONE),
            ]
        } else {
            vec![
                Sized::Min(0, MIN_INNER_SIZE.into(), ONE),
                Sized::Inner(0, FITTED, ONE),
            ]
        };
        assert_eq!(sized, expected, "zoom {saved_zoom}");
    }
}

#[test]
fn minimized_updates_pause_the_zoom_reset() {
    let ctx = context_with_zoom(1.2);
    let frame = Step::Frame(TALL, 1.0);
    let steps = [frame, Step::Minimized, frame, Step::Minimized, frame, frame];
    assert_eq!(
        size_commands(&ctx, &mut unfitted(), &steps),
        vec![
            Sized::Min(2, MIN_INNER_SIZE.into(), ONE),
            Sized::Inner(4, FITTED, ONE),
        ]
    );
}

#[test]
fn a_second_layout_pass_does_not_fit_on_the_mixed_frame() {
    let ctx = context_with_zoom(1.2);
    let steps = [
        Step::Frame(TALL, 1.0),
        Step::TwoPasses(TALL, 1.0),
        Step::Frame(TALL, 1.0),
    ];
    assert_eq!(
        size_commands(&ctx, &mut unfitted(), &steps),
        vec![
            Sized::Min(1, MIN_INNER_SIZE.into(), ONE),
            Sized::Inner(2, FITTED, ONE),
        ]
    );
}

#[test]
fn the_minimum_follows_the_display_scale() {
    let window = egui::vec2(980.0, 680.0);
    let steps = [
        Step::Frame(window, 1.0),
        Step::Frame(window, 1.0),
        Step::Frame(window, 1.0),
        Step::Frame(window, 1.5),
        Step::Frame(window, 1.5),
    ];
    let after_reset = size_commands(&context_with_zoom(1.2), &mut app(), &steps);
    assert_eq!(
        after_reset,
        vec![
            Sized::Min(1, MIN_INNER_SIZE.into(), ONE),
            Sized::Min(3, MIN_INNER_SIZE.into(), ONE),
        ]
    );
    let fresh = size_commands(&context_with_zoom(1.0), &mut app(), &steps);
    assert_eq!(
        fresh,
        vec![
            Sized::Min(0, MIN_INNER_SIZE.into(), ONE),
            Sized::Min(3, MIN_INNER_SIZE.into(), ONE),
        ]
    );
}

#[test]
fn a_tall_window_shrinks_and_moves_above_the_taskbar() {
    let outer = egui::Rect::from_min_size(egui::pos2(100.0, 60.0), TALL + egui::vec2(16.0, 40.0));
    assert_eq!(
        size_commands(
            &context_with_zoom(1.0),
            &mut unfitted(),
            &[Step::Placed(TALL, outer)]
        ),
        vec![
            Sized::Min(0, MIN_INNER_SIZE.into(), ONE),
            Sized::Inner(0, FITTED, ONE),
            Sized::Outer(0, egui::pos2(100.0, 14.0), ONE),
        ]
    );
}

#[test]
fn window_fit_waits_for_a_real_frame() {
    let ctx = context_with_zoom(1.0);
    let mut app = unfitted();
    let sized = size_commands(&ctx, &mut app, &[Step::Minimized]);
    assert!(sized.is_empty() && !app.window_fitted);
    let sized = size_commands(&ctx, &mut app, &[Step::Frame(TALL, 1.0)]);
    assert_eq!(
        sized,
        vec![
            Sized::Min(0, MIN_INNER_SIZE.into(), ONE),
            Sized::Inner(0, FITTED, ONE),
        ]
    );
    assert!(app.window_fitted);
}

/// Resizing would un-maximize it, and a later fit could resize a snapped or tiled window.
#[test]
fn a_maximized_start_is_never_resized() {
    let steps = [Step::Maximized(TALL), Step::Frame(TALL, 1.0)];
    let mut app = unfitted();
    assert_eq!(
        size_commands(&context_with_zoom(1.0), &mut app, &steps),
        vec![Sized::Min(0, MIN_INNER_SIZE.into(), ONE)]
    );
    assert!(app.window_fitted);
}

#[test]
fn frames_keep_coming_until_the_window_is_fitted() {
    let ctx = context_with_zoom(1.2);
    let mut app = unfitted();
    let mut frame = eframe::Frame::_new_kittest();
    for index in 0..3 {
        let (commands, repaint) = run_step(&ctx, &mut app, &mut frame, Step::TwoPasses(TALL, 1.0));
        let fitted = commands
            .iter()
            .any(|command| matches!(command, egui::ViewportCommand::InnerSize(_)));
        assert_eq!(fitted, index == 2, "frame {index}");
        assert!(fitted || repaint, "frame {index} asked for no next frame");
    }
}

#[test]
fn gears_works_on_both_installs() {
    let gears = tiny_poe2smoother::patches::patch_options(PatchId::LoadingScreen)
        .iter()
        .find(|option| option.key == "gears")
        .expect("gears option");
    for layout in [InstallLayout::ContentGgpk, InstallLayout::LooseBundles] {
        let mut app = GuiApp {
            active_group: GROUPS
                .iter()
                .position(|group| group.key == "items-ui")
                .expect("items group"),
            ..app()
        };
        app.selected_patches.insert(PatchId::LoadingScreen);
        app.options.set(PatchId::LoadingScreen, "gears", true);
        app.status.as_mut().unwrap().install_layout = layout;
        let mut harness = harness(app, DEFAULT);
        let (tip, area, gears_rect) = (
            rect(&harness, "Tip"),
            rect(&harness, "Area name"),
            rect(&harness, "Gears"),
        );
        assert!(
            same(gears_rect.left() - area.right(), area.left() - tip.right())
                && same(gears_rect.top(), tip.top()),
            "{layout:?}: {tip:?} {area:?} {gears_rect:?}"
        );
        let node = harness.get_by_label("Gears").accesskit_node();
        assert!(!node.is_disabled(), "{layout:?}");
        assert_eq!(
            node.toggled(),
            Some(egui::accesskit::Toggled::True),
            "{layout:?}"
        );
        harness.get_by_label("Gears").hover();
        harness.run_steps(40);
        assert!(
            harness.query_by_label(gears.description).is_some(),
            "{layout:?}"
        );
    }
}
