//! Whole-window layout checks at the real window sizes, read from the accessibility tree.

use std::path::PathBuf;
use std::sync::mpsc;

use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{Queryable, by};
use tiny_poe2smoother::app::{AppStatus, PatchState};
use tiny_poe2smoother::install::InstallLayout;
use tiny_poe2smoother::patches::{
    EffectLevel, EffectSkillCatalogEntry, MtxCatalogEntry, PatchId, all_patches,
};

use super::settings::GROUPS;
use super::theme;
use crate::{
    DEFAULT_INNER_SIZE, GuiApp, MIN_INNER_SIZE, effect_skill_catalog_rows, mtx_catalog_rows,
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
}

#[test]
fn apply_confirm_shrinks_after_a_long_title_list() {
    let short = |app: &mut GuiApp| {
        app.selected_patches = std::iter::once(PatchId::Camera).collect();
        app.confirm_apply = true;
    };
    let gap = |harness: &Harness<'_, GuiApp>| {
        rect(harness, "Cancel").top() - rect(harness, "Apply patches?").top()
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
            .query_by_label_contains("Reducing stays pending")
            .is_some()
    );
    let start = dialog_search(&harness).top();
    harness.state_mut().effects_search = "torch".to_string();
    harness.run_steps(8);
    assert!(
        harness
            .query_by_label_contains("Reducing stays pending")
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
