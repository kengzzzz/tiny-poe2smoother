#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]

mod applied;
mod gui;

use applied::AppliedSettings;
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use tiny_poe2smoother::app::{
    AppStatus, ApplyReport, PatchRequest, RestoreReport, apply_patches, load_effect_skill_catalog,
    load_monster_effect_catalog, load_other_effect_catalog, load_stat_catalog, load_status,
    restore_backup,
};
use tiny_poe2smoother::install::display_path;
use tiny_poe2smoother::patches::{
    AtlasHighlight, AtlasNode, ColorModEntry, EffectLevel, EffectSkillCatalogEntry,
    EffectSkillOverride, MinimapStyle, MonsterEffectCatalogEntry, MonsterEffectOverride,
    MonsterIconStyle, MtxCatalogEntry, ObjectIconStyle, ObjectKind, OtherEffectCatalogEntry,
    PatchId, PatchOptions, PatchParams, ProfileInfo, SAVED_SETTINGS_VERSION, all_patches,
    all_profiles, default_color_mods, display_stat_text, merge_with_defaults, parse_saved_patches,
    patch_info, patch_options,
};

const PREFS_KEY: &str = "tiny-poe2smoother.gui.v1";
const ZOOM_RANGE: RangeInclusive<f64> = 1.2..=2.8;
const MTX_PREFIX: &str = "metadata/effects/microtransactions/";
/// Fits 1280x800 with a taskbar.
const DEFAULT_INNER_SIZE: [f32; 2] = [980.0, 680.0];
const MIN_INNER_SIZE: [f32; 2] = [840.0, 620.0];
/// Taskbar, title bar, and cascade offset.
const SCREEN_MARGIN: f32 = 110.0;
const TASKBAR_ROOM: f32 = 56.0;

fn main() -> eframe::Result {
    tiny_poe2smoother::init_tracing();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(DEFAULT_INNER_SIZE)
            .with_min_inner_size(MIN_INNER_SIZE)
            .with_icon(gui::icon::app_icon()),
        ..Default::default()
    };
    let result = eframe::run_native(
        "tiny-poe2smoother",
        options,
        Box::new(|cc| {
            gui::theme::install_fonts(&cc.egui_ctx);
            gui::theme::install_style(&cc.egui_ctx);
            Ok(Box::new(GuiApp::new(cc.storage)))
        }),
    );
    // The Windows exe has no console to show the error.
    if let Err(err) = &result {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("tiny-poe2smoother")
            .set_description(format!(
                "The window could not open. Make sure your graphics driver is installed and supports OpenGL 2.0 or newer.\n\nDetails: {err}"
            ))
            .set_buttons(rfd::MessageButtons::Ok)
            .show();
    }
    result
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MessageKind {
    Info,
    Success,
    Error,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EffectsEditorTab {
    Skills,
    Monsters,
    Others,
}

struct GuiApp {
    game_dir_input: String,
    selected_patches: HashSet<PatchId>,
    options: PatchOptions,
    zoom: f64,
    minimap: MinimapStyle,
    monster_icons: MonsterIconStyle,
    object_icons: ObjectIconStyle,
    show_object_list: bool,
    objects_search: String,
    objects_filter_key: Option<String>,
    objects_filter_rows: Vec<ObjectKind>,
    atlas: AtlasHighlight,
    show_atlas_list: bool,
    atlas_search: String,
    atlas_catalog: Vec<AtlasRow>,
    atlas_error: Option<String>,
    atlas_filter_key: Option<String>,
    atlas_filter_rows: Vec<usize>,
    active_group: usize,
    settings_search: String,
    editing_folder: bool,
    preset_change: Option<PresetChange>,
    applied: Option<AppliedSettings>,
    applying: Option<AppliedSettings>,
    color_mods: Vec<ColorModEntry>,
    show_color_editor: bool,
    color_search: String,
    stat_catalog: Option<Vec<CatalogRow>>,
    catalog_task: Option<Receiver<Result<Vec<CatalogRow>, String>>>,
    catalog_threads: Arc<AtomicUsize>,
    catalog_error: Option<String>,
    stat_catalog_dir: Option<PathBuf>,
    color_filter_key: Option<ColorFilterKey>,
    color_filter_rows: Vec<ColorRowRef>,
    effect_overrides: HashMap<String, EffectLevel>,
    show_effects_editor: bool,
    effects_editor_tab: EffectsEditorTab,
    effects_search: String,
    effect_catalog: Option<Vec<EffectFolderRow>>,
    effect_catalog_task: Option<Receiver<Result<Vec<EffectFolderRow>, String>>>,
    effect_catalog_error: Option<String>,
    effect_catalog_dir: Option<PathBuf>,
    effects_filter_key: Option<(String, usize)>,
    effects_filter_rows: Vec<usize>,
    others_search: String,
    other_catalog: Option<Vec<OtherEffectRow>>,
    other_catalog_task: Option<Receiver<Result<Vec<OtherEffectRow>, String>>>,
    other_catalog_error: Option<String>,
    other_catalog_dir: Option<PathBuf>,
    others_filter_key: Option<(String, usize)>,
    others_filter_rows: Vec<usize>,
    kept_mtx: BTreeSet<String>,
    show_mtx_editor: bool,
    mtx_search: String,
    mtx_catalog: Vec<MtxRow>,
    mtx_filter_key: Option<(String, usize, bool)>,
    mtx_filter_rows: Vec<usize>,
    monster_overrides: HashMap<String, EffectLevel>,
    monsters_search: String,
    monster_catalog: Option<Vec<MonsterCatalogRow>>,
    monster_catalog_task: Option<Receiver<Result<Vec<MonsterCatalogRow>, String>>>,
    monster_catalog_error: Option<String>,
    monster_catalog_dir: Option<PathBuf>,
    monsters_filter_key: Option<(String, usize, bool)>,
    monsters_filter_rows: Vec<usize>,
    show_unnamed_monsters: bool,
    status: Option<AppStatus>,
    status_loader: fn(Option<PathBuf>) -> anyhow::Result<AppStatus>,
    applier: fn(PatchRequest) -> anyhow::Result<ApplyReport>,
    restorer: fn(Option<PathBuf>, Option<&Path>) -> anyhow::Result<RestoreReport>,
    message: String,
    message_kind: MessageKind,
    task: Option<Receiver<TaskResult>>,
    busy_label: Option<String>,
    confirm_apply: bool,
    confirm_restore: bool,
    show_game_running_dialog: bool,
    initialized: bool,
    window_fitted: bool,
    zoom_reset_frame: Option<u64>,
    min_size_scale: Option<f32>,
}

/// Lowercase copies keep per-keystroke filtering off the ~20k-entry catalog.
struct CatalogRow {
    stat_id: String,
    text: String,
    stat_id_lower: String,
    text_lower: String,
}

#[derive(Clone, Copy)]
enum ColorRowRef {
    Config(usize),
    Catalog(usize),
}

/// Query, config length, catalog length. Color and enabled edits don't invalidate it.
type ColorFilterKey = (String, usize, usize);

/// One row may own several folders when the game splits a skill's visuals.
struct EffectFolderRow {
    folders: Vec<String>,
    display: String,
    display_lower: String,
    search_lower: String,
    /// An `Arc`, so handing it to egui every frame doesn't copy the text.
    hover: Arc<egui::RichText>,
}

/// One row owns every variant sharing a display name. Unnamed rows hide behind "Show unnamed".
struct MonsterCatalogRow {
    monster_keys: Vec<String>,
    display: String,
    display_lower: String,
    search_lower: String,
    context: Option<String>,
    named: bool,
    hover: Arc<egui::RichText>,
}

struct OtherEffectRow {
    folder: String,
    display: String,
    display_lower: String,
    search_lower: String,
    hover: Arc<egui::RichText>,
}

struct MtxRow {
    folder: String,
    display: String,
    context: String,
    display_lower: String,
    search_lower: String,
    file_words: String,
    hover: Arc<egui::RichText>,
}

struct AtlasRow {
    id: String,
    name: String,
    also: String,
    name_lower: String,
    also_lower: String,
}

struct PresetChange {
    profile: usize,
    text: String,
    changes: gui::settings::Changes,
    before_selected: HashSet<PatchId>,
    before_options: PatchOptions,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct GuiPrefs {
    #[serde(default)]
    version: u32,
    game_dir_input: String,
    selected_patches: Vec<String>,
    #[serde(default)]
    options: PatchOptions,
    zoom: f64,
    #[serde(default)]
    minimap: MinimapStyle,
    #[serde(default)]
    monster_icons: MonsterIconStyle,
    #[serde(default)]
    object_icons: ObjectIconStyle,
    #[serde(default)]
    atlas: AtlasHighlight,
    /// Read only, to open the matching group after an upgrade.
    #[serde(default, skip_serializing)]
    active_category: usize,
    #[serde(default)]
    active_group: String,
    #[serde(default)]
    color_mods: Vec<ColorModEntry>,
    #[serde(default)]
    effect_skills: Vec<EffectSkillOverride>,
    #[serde(default)]
    monster_effects: Vec<MonsterEffectOverride>,
    #[serde(default)]
    kept_mtx: Vec<String>,
    #[serde(default)]
    applied: Option<AppliedSettings>,
}

enum TaskResult {
    Status(Result<AppStatus, String>),
    Apply {
        result: Result<ApplyReport, String>,
        status: Result<AppStatus, String>,
    },
    Restore {
        result: Result<RestoreReport, String>,
        status: Result<AppStatus, String>,
    },
}

impl Default for GuiApp {
    fn default() -> Self {
        let default_profile = &all_profiles()[0];
        Self {
            game_dir_input: String::new(),
            selected_patches: default_profile.patches.iter().copied().collect(),
            options: default_profile.options(),
            zoom: 2.4,
            minimap: MinimapStyle::DEFAULT,
            monster_icons: MonsterIconStyle::DEFAULT,
            object_icons: ObjectIconStyle::DEFAULT,
            show_object_list: false,
            objects_search: String::new(),
            objects_filter_key: None,
            objects_filter_rows: Vec::new(),
            atlas: AtlasHighlight::default(),
            show_atlas_list: false,
            atlas_search: String::new(),
            atlas_catalog: Vec::new(),
            atlas_error: None,
            atlas_filter_key: None,
            atlas_filter_rows: Vec::new(),
            active_group: 0,
            settings_search: String::new(),
            editing_folder: false,
            preset_change: None,
            applied: None,
            applying: None,
            color_mods: default_color_mods(),
            show_color_editor: false,
            color_search: String::new(),
            stat_catalog: None,
            catalog_task: None,
            catalog_threads: Arc::default(),
            catalog_error: None,
            stat_catalog_dir: None,
            color_filter_key: None,
            color_filter_rows: Vec::new(),
            effect_overrides: HashMap::new(),
            show_effects_editor: false,
            effects_editor_tab: EffectsEditorTab::Skills,
            effects_search: String::new(),
            effect_catalog: None,
            effect_catalog_task: None,
            effect_catalog_error: None,
            effect_catalog_dir: None,
            effects_filter_key: None,
            effects_filter_rows: Vec::new(),
            others_search: String::new(),
            other_catalog: None,
            other_catalog_task: None,
            other_catalog_error: None,
            other_catalog_dir: None,
            others_filter_key: None,
            others_filter_rows: Vec::new(),
            kept_mtx: BTreeSet::new(),
            show_mtx_editor: false,
            mtx_search: String::new(),
            mtx_catalog: Vec::new(),
            mtx_filter_key: None,
            mtx_filter_rows: Vec::new(),
            monster_overrides: HashMap::new(),
            monsters_search: String::new(),
            monster_catalog: None,
            monster_catalog_task: None,
            monster_catalog_error: None,
            monster_catalog_dir: None,
            monsters_filter_key: None,
            monsters_filter_rows: Vec::new(),
            show_unnamed_monsters: false,
            status: None,
            status_loader: load_status,
            applier: apply_patches,
            restorer: restore_backup,
            message: "Ready.".to_string(),
            message_kind: MessageKind::Info,
            task: None,
            busy_label: None,
            confirm_apply: false,
            confirm_restore: false,
            show_game_running_dialog: false,
            initialized: false,
            window_fitted: false,
            zoom_reset_frame: None,
            min_size_scale: None,
        }
    }
}

impl eframe::App for GuiApp {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, PREFS_KEY, &self.prefs());
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.initialized {
            self.initialized = true;
            self.spawn_status();
        }
        if self.catalogs_loading() {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        self.poll_task(ctx);
        self.poll_catalog(ctx);
        self.poll_effect_catalog(ctx);
        self.poll_other_effect_catalog(ctx);
        self.poll_monster_catalog(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // Both need a real screen rect, which only a frame has. Before the first frame and in a
        // logic-only update it is a 10000 point placeholder.
        let zoom_settled = self.settle_zoom_and_minimum(ui.ctx());
        if zoom_settled && !self.window_fitted {
            self.window_fitted = fit_window_to_monitor(ui.ctx());
        }
        gui::views::draw(self, ui);
    }
}

/// Counts live catalog threads, since a path change drops their task handles.
struct CatalogThread(Arc<AtomicUsize>);

impl CatalogThread {
    fn start(count: &Arc<AtomicUsize>) -> Self {
        count.fetch_add(1, Ordering::SeqCst);
        Self(Arc::clone(count))
    }
}

impl Drop for CatalogThread {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Returns false until the monitor size is known.
fn fit_window_to_monitor(ctx: &egui::Context) -> bool {
    // inner_rect is None on Wayland.
    let (monitor, inner, outer, maximized) = ctx.input(|i| {
        let viewport = i.viewport();
        (
            viewport.monitor_size,
            i.viewport_rect().size(),
            viewport.outer_rect,
            viewport.maximized == Some(true) || viewport.fullscreen == Some(true),
        )
    });
    let Some(monitor) = monitor else {
        return false;
    };
    // Resizing would un-maximize it on Windows.
    if maximized {
        return true;
    }
    let max_height = (monitor.y - SCREEN_MARGIN).max(MIN_INNER_SIZE[1]);
    let shrink = (inner.y - max_height).max(0.0);
    if shrink > 0.0 {
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
            inner.x, max_height,
        )));
    }
    // Windows cascades new windows down under the taskbar.
    if let Some(outer) = outer {
        let top = (monitor.y - TASKBAR_ROOM - (outer.height() - shrink)).max(0.0);
        let on_origin_monitor = outer.min.x >= 0.0
            && outer.min.y >= 0.0
            && outer.min.x < monitor.x
            && outer.min.y < monitor.y;
        if on_origin_monitor && outer.min.y > top {
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(
                outer.min.x,
                top,
            )));
        }
    }
    true
}

impl GuiApp {
    fn new(storage: Option<&dyn eframe::Storage>) -> Self {
        storage
            .and_then(|storage| eframe::get_value::<GuiPrefs>(storage, PREFS_KEY))
            .map(Self::from_prefs)
            .unwrap_or_default()
    }

    fn from_prefs(prefs: GuiPrefs) -> Self {
        let mut options = prefs.options;
        let selected_patches =
            parse_saved_patches(&prefs.selected_patches, &mut options, prefs.version);
        let (mut selected_patches, options) =
            if selected_patches.is_empty() && !prefs.selected_patches.is_empty() {
                let defaults = Self::default();
                (defaults.selected_patches, defaults.options)
            } else {
                (selected_patches, options)
            };
        // Both Lighting rows show off then, so a kept selection would be invisible.
        if !options.any_enabled(PatchId::Light) {
            selected_patches.remove(&PatchId::Light);
        }
        // An empty list means no saved color config yet. Otherwise saved edits win.
        let color_mods = if prefs.color_mods.is_empty() {
            default_color_mods()
        } else {
            merge_with_defaults(prefs.color_mods)
        };
        // Stale folders from older game versions stay and simply match no path.
        let effect_overrides = prefs
            .effect_skills
            .into_iter()
            .filter(|entry| entry.level != EffectLevel::Reduced)
            .map(|entry| (entry.folder.to_ascii_lowercase(), entry.level))
            .collect();
        // Stale monster keys likewise resolve to no paths.
        let monster_overrides = prefs
            .monster_effects
            .into_iter()
            .filter(|entry| entry.level != EffectLevel::Reduced)
            .map(|entry| (entry.monster.to_ascii_lowercase(), entry.level))
            .collect();
        let mut app = Self {
            game_dir_input: prefs.game_dir_input,
            selected_patches,
            options,
            zoom: prefs.zoom.clamp(*ZOOM_RANGE.start(), *ZOOM_RANGE.end()),
            minimap: prefs.minimap.clamped(),
            monster_icons: prefs.monster_icons,
            object_icons: prefs.object_icons,
            atlas: prefs.atlas,
            active_group: gui::settings::group_index(&prefs.active_group)
                .unwrap_or_else(|| gui::settings::group_for_old_category(prefs.active_category)),
            color_mods,
            effect_overrides,
            monster_overrides,
            kept_mtx: prefs
                .kept_mtx
                .into_iter()
                .map(|folder| folder.to_ascii_lowercase())
                .collect(),
            applied: prefs.applied,
            ..Self::default()
        };
        // Versions before 0.12.0 didn't save this. The settings they saved are the best guess
        // for what the game has, and it lets the first change after an update show.
        if app.applied.is_none() {
            app.applied = Some(AppliedSettings::of(&app));
        }
        app
    }

    fn prefs(&self) -> GuiPrefs {
        let selected_patches = all_patches()
            .iter()
            .filter(|patch| self.selected_patches.contains(&patch.id))
            .map(|patch| patch.name.to_string())
            .collect();
        GuiPrefs {
            version: SAVED_SETTINGS_VERSION,
            game_dir_input: self.game_dir_input.clone(),
            selected_patches,
            options: self.options.clone(),
            zoom: self.zoom,
            minimap: self.minimap,
            monster_icons: self.monster_icons,
            object_icons: self.object_icons,
            atlas: self.atlas.clone(),
            active_category: 0,
            active_group: gui::settings::GROUPS
                .get(self.active_group)
                .map_or("", |group| group.key)
                .to_string(),
            color_mods: self.color_mods.clone(),
            effect_skills: self.effect_skill_overrides(),
            monster_effects: self.monster_effect_overrides(),
            kept_mtx: self.kept_mtx.iter().cloned().collect(),
            applied: self.applied.clone(),
        }
    }

    /// Sorted for a stable prefs and request order.
    fn effect_skill_overrides(&self) -> Vec<EffectSkillOverride> {
        let mut overrides: Vec<EffectSkillOverride> = self
            .effect_overrides
            .iter()
            .map(|(folder, level)| EffectSkillOverride {
                folder: folder.clone(),
                level: *level,
            })
            .collect();
        overrides.sort_by(|a, b| a.folder.cmp(&b.folder));
        overrides
    }

    /// Sorted for a stable prefs and request order.
    fn monster_effect_overrides(&self) -> Vec<MonsterEffectOverride> {
        let mut overrides: Vec<MonsterEffectOverride> = self
            .monster_overrides
            .iter()
            .map(|(monster, level)| MonsterEffectOverride {
                monster: monster.clone(),
                level: *level,
            })
            .collect();
        overrides.sort_by(|a, b| a.monster.cmp(&b.monster));
        overrides
    }

    fn active_profile(&self) -> Option<usize> {
        all_profiles()
            .iter()
            .position(|profile| profile.matches(&self.selected_patches, &self.options))
    }

    fn apply_profile(&mut self, profile: &ProfileInfo) {
        self.selected_patches = profile.patches.iter().copied().collect();
        self.options = profile.options();
    }

    fn apply_preset(&mut self, index: usize) {
        let profile = &all_profiles()[index];
        let before_selected = self.selected_patches.clone();
        let before_options = self.options.clone();
        self.apply_profile(profile);
        let changes = gui::settings::diff(
            (&before_selected, &before_options),
            (&self.selected_patches, &self.options),
        );
        let on = changes.turned_on;
        let off = changes.turned_off;
        let setting = |count| if count == 1 { "setting" } else { "settings" };
        let text = match (on, off) {
            (0, 0) => {
                self.preset_change = None;
                return;
            }
            (on, 0) => format!("{} turned on {on} {}", profile.title, setting(on)),
            (0, off) => format!("{} turned off {off} {}", profile.title, setting(off)),
            (on, off) => format!(
                "{} turned on {on} {} and turned off {off}",
                profile.title,
                setting(on)
            ),
        };
        self.preset_change = Some(PresetChange {
            profile: index,
            text,
            changes,
            before_selected,
            before_options,
        });
    }

    fn undo_preset(&mut self) {
        if let Some(change) = self.preset_change.take() {
            self.selected_patches = change.before_selected;
            self.options = change.before_options;
        }
    }

    fn is_busy(&self) -> bool {
        self.task.is_some()
    }

    /// Catalog loads map Content.ggpk, which blocks Restore on Windows.
    fn catalogs_loading(&self) -> bool {
        self.catalog_threads.load(Ordering::SeqCst) > 0
    }

    fn set_message(&mut self, message: impl Into<String>, kind: MessageKind) {
        self.message = message.into();
        self.message_kind = kind;
    }

    fn patch_request(&self) -> Result<PatchRequest, String> {
        if self.selected_patches.is_empty() {
            return Err("Turn on at least one setting first.".to_string());
        }
        let mut patches = all_patches()
            .iter()
            .filter(|patch| self.selected_patches.contains(&patch.id))
            .map(|patch| patch.id)
            .collect::<Vec<_>>();
        if patches.contains(&PatchId::Camera) {
            patches.retain(|patch| *patch != PatchId::Camera);
            patches.push(PatchId::Camera);
        }
        if patches.contains(&PatchId::ColorMods)
            && !self.color_mods.iter().any(|entry| entry.enabled)
        {
            return Err(
                "Color mod text is on but no mods are colored. Open Mod colors to pick some."
                    .to_string(),
            );
        }
        if patches.contains(&PatchId::MtxSoft) && self.every_mtx_kept() {
            return Err(
                "Remove MTX effects is on but every MTX is kept. Open MTX to keep and uncheck some."
                    .to_string(),
            );
        }
        if patches.contains(&PatchId::AtlasNodes) && self.atlas.nodes.is_empty() {
            return Err(
                "Highlight Atlas nodes is on but no nodes are picked. Open Atlas nodes to pick some."
                    .to_string(),
            );
        }
        if let Some(patch) = patches
            .iter()
            .find(|patch| !self.options.any_enabled(**patch))
        {
            return Err(format!(
                "{} is on but all of its options are off.",
                patch_info(*patch).title
            ));
        }
        Ok(PatchRequest {
            game_dir: self.game_dir(),
            patches,
            params: PatchParams {
                zoom: self.zoom,
                minimap: self.minimap,
                monster_icons: self.monster_icons,
                object_icons: self.object_icons,
                atlas: self.atlas.clone(),
                options: self.options.clone(),
                color_mods: self.color_mods.clone(),
                effect_skills: self.effect_skill_overrides(),
                monster_effects: self.monster_effect_overrides(),
                kept_mtx: self.requested_kept_mtx(),
            },
            forget_backup_of: None,
        })
    }

    /// A hidden portal row stays saved, but sending it would still protect its references.
    fn requested_kept_mtx(&self) -> Vec<String> {
        let portals = self.options.enabled(PatchId::MtxSoft, "town_portals");
        self.kept_mtx
            .iter()
            .filter(|folder| mtx_folder_listed(folder, portals))
            .cloned()
            .collect()
    }

    fn game_dir(&self) -> Option<PathBuf> {
        let trimmed = self.game_dir_input.trim();
        // Explorer's Copy as path wraps the folder in quotes, which Windows paths can't hold.
        let unquoted = if cfg!(windows) {
            trimmed
                .strip_prefix('"')
                .and_then(|rest| rest.strip_suffix('"'))
                .unwrap_or(trimmed)
        } else {
            trimmed
        };
        if unquoted.is_empty() {
            None
        } else {
            Some(PathBuf::from(unquoted))
        }
    }

    /// egui saves its zoom between runs, and older versions let the keyboard change it.
    /// Returns whether this frame's input is all at zoom 1.0. egui-winit samples the monitor
    /// before a frame and egui rescales only the screen rect, so the frame after a reset is mixed.
    fn settle_zoom_and_minimum(&mut self, ctx: &egui::Context) -> bool {
        let frame = ctx.cumulative_frame_nr();
        if ctx.zoom_factor().to_bits() != 1.0_f32.to_bits() {
            ctx.set_zoom_factor(1.0);
            self.zoom_reset_frame = Some(frame);
            return false;
        }
        // egui-winit sets the minimum in pixels for one display scale, which can change before
        // the first frame or later, and after a reset it also carried the old zoom.
        let scale = ctx.native_pixels_per_point().unwrap_or(1.0);
        if self.min_size_scale.replace(scale).map(f32::to_bits) != Some(scale.to_bits()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(MIN_INNER_SIZE.into()));
        }
        let settled = self.zoom_reset_frame.is_none_or(|reset| frame >= reset + 2);
        if !settled {
            // eframe drops a repaint request two passes old, so a frame drawn twice loses it.
            ctx.request_repaint();
        }
        settled
    }

    fn spawn_status(&mut self) {
        self.invalidate_catalogs_if_stale();
        let game_dir = self.game_dir();
        let loader = self.status_loader;
        self.status = None;
        self.spawn("Finding the game…", move || {
            TaskResult::Status(loader(game_dir).map_err(|err| format!("{err:#}")))
        });
    }

    fn select_game_dir(&mut self, path: &Path) {
        self.game_dir_input = display_path(path);
        self.spawn_status();
    }

    fn spawn_autodetect(&mut self) {
        let loader = self.status_loader;
        self.status = None;
        self.spawn("Finding the game…", move || {
            TaskResult::Status(loader(None).map_err(|err| format!("{err:#}")))
        });
    }

    fn spawn_apply(&mut self, request: PatchRequest) {
        self.preset_change = None;
        self.applying = Some(AppliedSettings::of(self));
        let game_dir = request.game_dir.clone();
        let applier = self.applier;
        // Refresh even on failure, which can leave a backup to Restore.
        self.spawn("Applying your settings…", move || {
            let result = applier(request).map_err(|err| format!("{err:#}"));
            let status = load_status(game_dir).map_err(|err| format!("{err:#}"));
            TaskResult::Apply { result, status }
        });
    }

    fn spawn_restore(&mut self, forget_backup_of: Option<PathBuf>) {
        let game_dir = self.game_dir();
        let restorer = self.restorer;
        self.spawn("Restoring the original files…", move || {
            let result = restorer(game_dir.clone(), forget_backup_of.as_deref())
                .map_err(|err| format!("{err:#}"));
            let status = load_status(game_dir).map_err(|err| format!("{err:#}"));
            TaskResult::Restore { result, status }
        });
    }

    fn spawn(&mut self, label: &str, work: impl FnOnce() -> TaskResult + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        self.task = Some(rx);
        self.busy_label = Some(label.to_string());
        self.set_message(label, MessageKind::Info);
        thread::spawn(move || {
            let _ = tx.send(work());
        });
    }

    fn poll_task(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.task else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(33));
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.task = None;
                self.busy_label = None;
                self.set_message("Background task failed unexpectedly.", MessageKind::Error);
                return;
            }
        };

        self.task = None;
        self.busy_label = None;

        match result {
            TaskResult::Status(result) => match result {
                Ok(status) => {
                    self.apply_status(status);
                    self.editing_folder = false;
                    self.set_message("Game found.", MessageKind::Success);
                }
                Err(err) => self.set_message(err, MessageKind::Error),
            },
            TaskResult::Apply { result, status } => {
                match status {
                    Ok(status) => self.apply_status(status),
                    Err(_) => self.status = None,
                }
                let applying = self.applying.take();
                match result {
                    Ok(report) => {
                        self.applied = applying;
                        const APPLIED: &str = "Applied. You can start the game now.";
                        // The footer shows one cut line, so the note goes first.
                        match report.gears_note {
                            Some(note) => {
                                self.set_message(format!("{note} {APPLIED}"), MessageKind::Info);
                            }
                            None => self.set_message(APPLIED, MessageKind::Success),
                        }
                    }
                    Err(err) => self.set_message(err, MessageKind::Error),
                }
            }
            TaskResult::Restore { result, status } => {
                match status {
                    Ok(status) => self.apply_status(status),
                    Err(_) => self.status = None,
                }
                match result {
                    Ok(report) => {
                        self.applied = None;
                        let message = if report.backup_removed && report.restored_files == 0 {
                            "Old backup removed."
                        } else if report.restored_files == 0 {
                            "No backup found."
                        } else {
                            "Original game files restored."
                        };
                        self.set_message(message, MessageKind::Success);
                    }
                    Err(err) => self.set_message(err, MessageKind::Error),
                }
            }
        }
    }

    fn apply_status(&mut self, status: AppStatus) {
        self.game_dir_input = display_path(&status.game_dir);
        self.invalidate_catalogs_if_stale();
        self.mtx_catalog = mtx_catalog_rows(&status.mtx_catalog);
        self.mtx_filter_key = None;
        (self.atlas_catalog, self.atlas_error) = match &status.atlas_nodes {
            Ok(nodes) => (atlas_catalog_rows(nodes), None),
            Err(err) => (Vec::new(), Some(err.clone())),
        };
        self.atlas_filter_key = None;
        self.status = Some(status);
    }

    fn listed_mtx_rows(&self) -> impl Iterator<Item = (usize, &MtxRow)> {
        let portals = self.options.enabled(PatchId::MtxSoft, "town_portals");
        self.mtx_catalog
            .iter()
            .enumerate()
            .filter(move |(_, row)| mtx_folder_listed(&row.folder, portals))
    }

    fn refresh_mtx_filter(&mut self) {
        let portals = self.options.enabled(PatchId::MtxSoft, "town_portals");
        let fresh = self
            .mtx_filter_key
            .as_ref()
            .is_some_and(|(query, catalog, listed_portals)| {
                *query == self.mtx_search
                    && *catalog == self.mtx_catalog.len()
                    && *listed_portals == portals
            });
        if !fresh {
            let query = gui::search::SearchQuery::parse(&self.mtx_search);
            let (by_name, by_file): (Vec<_>, Vec<_>) = self
                .listed_mtx_rows()
                .filter(|(_, row)| query.matches(&row.file_words, &row.search_lower))
                .partition(|(_, row)| query.matches(&row.search_lower, &row.display_lower));
            self.mtx_filter_rows = by_name
                .into_iter()
                .chain(by_file)
                .map(|(idx, _)| idx)
                .collect();
            self.mtx_filter_key = Some((self.mtx_search.clone(), self.mtx_catalog.len(), portals));
        }
    }

    fn set_filtered_mtx_kept(&mut self, kept: bool) {
        self.refresh_mtx_filter();
        for &idx in &self.mtx_filter_rows {
            let folder = &self.mtx_catalog[idx].folder;
            if kept {
                self.kept_mtx.insert(folder.clone());
            } else {
                self.kept_mtx.remove(folder);
            }
        }
    }

    fn refresh_objects_filter(&mut self) {
        if self.objects_filter_key.as_ref() == Some(&self.objects_search) {
            return;
        }
        let query = gui::search::SearchQuery::parse(&self.objects_search);
        self.objects_filter_rows = patch_options(PatchId::ObjectIcons)
            .iter()
            .filter(|option| {
                query.matches(
                    &option.label.to_lowercase(),
                    &option.description.to_lowercase(),
                )
            })
            .filter_map(|option| ObjectKind::from_key(option.key))
            .collect();
        self.objects_filter_key = Some(self.objects_search.clone());
    }

    fn set_filtered_objects_marked(&mut self, marked: bool) {
        self.refresh_objects_filter();
        let setting = gui::settings::setting_for(PatchId::ObjectIcons);
        for kind in &self.objects_filter_rows {
            setting.set_option(
                kind.key(),
                marked,
                &mut self.selected_patches,
                &mut self.options,
            );
        }
    }

    fn marked_object_count(&self) -> usize {
        patch_options(PatchId::ObjectIcons)
            .iter()
            .filter(|option| self.options.enabled(PatchId::ObjectIcons, option.key))
            .count()
    }

    fn open_atlas_list(&mut self) {
        // Picked nodes go first, but only on opening, so a row never moves under the pointer.
        self.atlas_filter_key = None;
        self.show_atlas_list = true;
    }

    fn refresh_atlas_filter(&mut self) {
        if self.atlas_filter_key.as_ref() == Some(&self.atlas_search) {
            return;
        }
        let query = gui::search::SearchQuery::parse(&self.atlas_search);
        let (mut rows, others): (Vec<_>, Vec<_>) = (0..self.atlas_catalog.len())
            .filter(|&index| {
                let row = &self.atlas_catalog[index];
                query.matches(&row.name_lower, &row.also_lower)
            })
            .partition(|&index| self.atlas.nodes.contains(&self.atlas_catalog[index].id));
        rows.extend(others);
        self.atlas_filter_rows = rows;
        self.atlas_filter_key = Some(self.atlas_search.clone());
    }

    fn set_filtered_nodes_highlighted(&mut self, highlighted: bool) {
        self.refresh_atlas_filter();
        for &index in &self.atlas_filter_rows {
            let id = &self.atlas_catalog[index].id;
            if highlighted {
                self.atlas.nodes.insert(id.clone());
            } else {
                self.atlas.nodes.remove(id);
            }
        }
    }

    fn highlighted_node_count(&self) -> usize {
        self.atlas_catalog
            .iter()
            .filter(|row| self.atlas.nodes.contains(&row.id))
            .count()
    }

    fn kept_original_mtx_count(&self) -> usize {
        if self.kept_mtx.is_empty() {
            return 0;
        }
        self.listed_mtx_rows()
            .filter(|(_, row)| self.kept_mtx.contains(&row.folder))
            .count()
    }

    fn every_mtx_kept(&self) -> bool {
        let mut listed = self.listed_mtx_rows().peekable();
        listed.peek().is_some() && listed.all(|(_, row)| self.kept_mtx.contains(&row.folder))
    }

    /// Overrides survive. Only the catalog and its caches reset.
    fn invalidate_stat_catalog_if_stale(&mut self, game_dir: Option<&Path>) {
        if self.stat_catalog_dir.as_deref() != game_dir {
            self.stat_catalog = None;
            self.catalog_task = None;
            self.catalog_error = None;
            self.color_filter_key = None;
            self.color_filter_rows.clear();
        }
    }

    /// Not `spawn`, which would lock the whole UI while the editor should stay usable.
    fn ensure_catalog_loading(&mut self) {
        let game_dir = self.game_dir();
        self.invalidate_stat_catalog_if_stale(game_dir.as_deref());
        if self.stat_catalog.is_some() || self.catalog_task.is_some() {
            return;
        }
        self.catalog_error = None;
        let (tx, rx) = mpsc::channel();
        self.catalog_task = Some(rx);
        self.stat_catalog_dir.clone_from(&game_dir);
        let busy = CatalogThread::start(&self.catalog_threads);
        thread::spawn(move || {
            let _busy = busy;
            let result = load_stat_catalog(game_dir)
                .map(|entries| {
                    entries
                        .into_iter()
                        .map(|entry| {
                            let text = display_stat_text(&entry.text);
                            CatalogRow {
                                stat_id_lower: entry.stat_id.to_lowercase(),
                                text_lower: text.to_lowercase(),
                                stat_id: entry.stat_id,
                                text,
                            }
                        })
                        .collect()
                })
                .map_err(|err| format!("{err:#}"));
            let _ = tx.send(result);
        });
    }

    fn poll_catalog(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.catalog_task else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok(rows)) => {
                self.catalog_task = None;
                self.stat_catalog = Some(rows);
            }
            Ok(Err(err)) => {
                self.catalog_task = None;
                self.catalog_error = Some(err);
            }
            Err(mpsc::TryRecvError::Empty) => {
                if self.show_color_editor {
                    ctx.request_repaint_after(std::time::Duration::from_millis(33));
                }
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.catalog_task = None;
                self.catalog_error = Some("mod catalog task failed".to_string());
            }
        }
    }

    fn catalog_text(&self, stat_id: &str) -> Option<&str> {
        let catalog = self.stat_catalog.as_ref()?;
        let idx = catalog
            .binary_search_by(|row| row.stat_id.as_str().cmp(stat_id))
            .ok()?;
        let text = catalog[idx].text.as_str();
        (!text.is_empty()).then_some(text)
    }

    /// Configured entries first, then catalog suggestions. Cached until the query,
    /// config, or catalog changes.
    fn refresh_color_filter(&mut self) {
        let catalog_len = self.stat_catalog.as_ref().map_or(0, Vec::len);
        let fresh = self
            .color_filter_key
            .as_ref()
            .is_some_and(|(query, mods, catalog)| {
                *query == self.color_search
                    && *mods == self.color_mods.len()
                    && *catalog == catalog_len
            });
        if !fresh {
            let query = gui::search::SearchQuery::parse(&self.color_search);
            let matches =
                |stat_id_lower: &str, text_lower: &str| query.matches(stat_id_lower, text_lower);
            let mut rows = Vec::new();
            for (idx, entry) in self.color_mods.iter().enumerate() {
                let text_lower = self
                    .catalog_text(&entry.stat_id)
                    .map(str::to_lowercase)
                    .unwrap_or_default();
                if matches(&entry.stat_id.to_lowercase(), &text_lower) {
                    rows.push(ColorRowRef::Config(idx));
                }
            }
            if let Some(catalog) = &self.stat_catalog {
                let configured: HashSet<&str> = self
                    .color_mods
                    .iter()
                    .map(|entry| entry.stat_id.as_str())
                    .collect();
                for (idx, row) in catalog.iter().enumerate() {
                    if configured.contains(row.stat_id.as_str()) {
                        continue;
                    }
                    if matches(&row.stat_id_lower, &row.text_lower) {
                        rows.push(ColorRowRef::Catalog(idx));
                    }
                }
            }
            self.color_filter_rows = rows;
            self.color_filter_key = Some((
                self.color_search.clone(),
                self.color_mods.len(),
                catalog_len,
            ));
        }
    }

    /// Overrides survive because stale folders simply match no path.
    fn invalidate_effect_catalog_if_stale(&mut self, game_dir: Option<&Path>) {
        if self.effect_catalog_dir.as_deref() != game_dir {
            self.effect_catalog = None;
            self.effect_catalog_task = None;
            self.effect_catalog_error = None;
            self.effects_filter_key = None;
            self.effects_filter_rows.clear();
        }
    }

    /// Not `spawn`, so the editor stays usable while it loads.
    fn ensure_effect_catalog_loading(&mut self) {
        let game_dir = self.game_dir();
        self.invalidate_effect_catalog_if_stale(game_dir.as_deref());
        if self.effect_catalog.is_some() || self.effect_catalog_task.is_some() {
            return;
        }
        self.effect_catalog_error = None;
        let (tx, rx) = mpsc::channel();
        self.effect_catalog_task = Some(rx);
        self.effect_catalog_dir.clone_from(&game_dir);
        let busy = CatalogThread::start(&self.catalog_threads);
        thread::spawn(move || {
            let _busy = busy;
            let result = load_effect_skill_catalog(game_dir)
                .map(effect_skill_catalog_rows)
                .map_err(|err| format!("{err:#}"));
            let _ = tx.send(result);
        });
    }

    fn poll_effect_catalog(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.effect_catalog_task else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok(rows)) => {
                self.effect_catalog_task = None;
                self.effect_catalog = Some(rows);
            }
            Ok(Err(err)) => {
                self.effect_catalog_task = None;
                self.effect_catalog_error = Some(err);
            }
            Err(mpsc::TryRecvError::Empty) => {
                if self.show_effects_editor {
                    ctx.request_repaint_after(std::time::Duration::from_millis(33));
                }
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.effect_catalog_task = None;
                self.effect_catalog_error = Some("skill catalog task failed".to_string());
            }
        }
    }

    /// Level edits never invalidate the cache.
    fn refresh_effects_filter(&mut self) {
        let catalog_len = self.effect_catalog.as_ref().map_or(0, Vec::len);
        let fresh = self
            .effects_filter_key
            .as_ref()
            .is_some_and(|(query, catalog)| {
                *query == self.effects_search && *catalog == catalog_len
            });
        if !fresh {
            let query = gui::search::SearchQuery::parse(&self.effects_search);
            self.effects_filter_rows = self
                .effect_catalog
                .as_deref()
                .unwrap_or_default()
                .iter()
                .enumerate()
                .filter(|(_, row)| query.matches(&row.search_lower, &row.display_lower))
                .map(|(idx, _)| idx)
                .collect();
            self.effects_filter_key = Some((self.effects_search.clone(), catalog_len));
        }
    }

    fn apply_effect_level_to_filtered_rows(&mut self, level: EffectLevel) -> bool {
        self.refresh_effects_filter();
        let catalog = self.effect_catalog.as_deref().unwrap_or_default();
        let folders: Vec<String> = self
            .effects_filter_rows
            .iter()
            .flat_map(|&idx| catalog[idx].folders.iter().cloned())
            .collect();
        self.set_skill_folders_level(&folders, level)
    }

    fn set_skill_folders_level(&mut self, folders: &[String], level: EffectLevel) -> bool {
        if level == EffectLevel::Full {
            for folder in folders {
                self.effect_overrides
                    .insert(folder.to_ascii_lowercase(), level);
            }
            return true;
        }
        let removal: Vec<String> = folders
            .iter()
            .map(|folder| folder.to_ascii_lowercase())
            .collect();
        if !self.expand_effect_ancestors_for_removal(&removal) {
            return false;
        }
        for folder in removal {
            self.effect_overrides.remove(&folder);
        }
        true
    }

    fn effect_level_for_folders(&self, folders: &[String]) -> Option<EffectLevel> {
        let mut levels = folders
            .iter()
            .map(|folder| self.effective_effect_level(folder));
        let first = levels.next()?;
        levels.all(|level| level == first).then_some(first)
    }

    fn effective_effect_level(&self, folder: &str) -> EffectLevel {
        // Catalog folders are already lowercase, so the caption's per-folder calls don't allocate.
        let folder: Cow<'_, str> = if folder.bytes().any(|b| b.is_ascii_uppercase()) {
            Cow::Owned(folder.to_ascii_lowercase())
        } else {
            Cow::Borrowed(folder)
        };
        if self.effect_overrides.get(folder.as_ref()).copied() == Some(EffectLevel::Full) {
            return EffectLevel::Full;
        }
        let bytes = folder.as_bytes();
        for (idx, byte) in bytes.iter().enumerate() {
            if *byte == b'/'
                && self.effect_overrides.get(&folder[..idx]).copied() == Some(EffectLevel::Full)
            {
                return EffectLevel::Full;
            }
        }
        EffectLevel::Reduced
    }

    /// Particles alone needs the editor too, since Full scopes protect particles.
    fn effects_editor_accessible(&self) -> bool {
        self.selected_patches.contains(&PatchId::Effects)
            || self.selected_patches.contains(&PatchId::Particles)
    }

    fn effect_ancestors_for_removal<'a>(
        &'a self,
        removal: &'a [String],
    ) -> impl Iterator<Item = &'a str> {
        self.full_effect_keys().filter(move |key| {
            removal
                .iter()
                .any(|folder| is_folder_ancestor_ignore_case(key, folder))
        })
    }

    fn full_effect_keys(&self) -> impl Iterator<Item = &str> {
        self.effect_overrides
            .iter()
            .filter(|(_, level)| **level == EffectLevel::Full)
            .map(|(key, _)| key.as_str())
    }

    /// Only broad-ancestor migration needs catalogs. Ground-only ancestors need just Others.
    fn effect_ancestor_blocked(&self, ancestor: &str) -> bool {
        self.other_catalog.is_none()
            || (self.effect_catalog.is_none() && !is_ground_effects_scope(ancestor))
    }

    fn effect_catalogs_loaded(&self) -> bool {
        self.effect_catalog.is_some() && self.other_catalog.is_some()
    }

    fn invalidate_effect_catalogs_if_stale(&mut self) {
        let game_dir = self.game_dir();
        self.invalidate_effect_catalog_if_stale(game_dir.as_deref());
        self.invalidate_other_effect_catalog_if_stale(game_dir.as_deref());
    }

    /// Runs when the install changes, because the main screen counts with these lists
    /// even while the editor is closed.
    fn invalidate_catalogs_if_stale(&mut self) {
        self.invalidate_effect_catalogs_if_stale();
        let game_dir = self.game_dir();
        self.invalidate_monster_catalog_if_stale(game_dir.as_deref());
    }

    /// The editor drops stale catalogs once per frame, before any row calls this.
    fn can_reduce_effect_folders(&self, removal: &[String]) -> bool {
        self.effect_catalogs_loaded()
            || self
                .effect_ancestors_for_removal(removal)
                .all(|ancestor| !self.effect_ancestor_blocked(ancestor))
    }

    /// Same answer as `can_reduce_effect_folders` on all of `folders`, without collecting them.
    /// It runs every frame while a catalog loads.
    fn can_reduce_effect_folder_set<'a>(
        &self,
        mut folders: impl Iterator<Item = &'a String>,
    ) -> bool {
        self.effect_catalogs_loaded()
            || !folders.any(|folder| {
                folder.contains('/')
                    && self.full_effect_keys().any(|key| {
                        is_folder_ancestor_ignore_case(key, folder)
                            && self.effect_ancestor_blocked(key)
                    })
            })
    }

    /// Runs every repaint, so it stays linear.
    fn kept_original_effect_skill_count(&self) -> usize {
        if self.effect_overrides.is_empty() {
            return 0;
        }
        let catalog = self.effect_catalog.as_deref().unwrap_or(&[]);
        // A mixed row from stale prefs still renders some original visuals, so it counts.
        let catalog_kept = catalog
            .iter()
            .filter(|row| {
                row.folders
                    .iter()
                    .any(|folder| self.effective_effect_level(folder) == EffectLevel::Full)
            })
            .count();
        let cataloged: HashSet<&str> = catalog
            .iter()
            .flat_map(|row| row.folders.iter().map(String::as_str))
            .collect();
        // Once the Others catalog loads, its folders count under Others.
        let other_folders: Vec<&str> = self
            .other_catalog
            .as_deref()
            .unwrap_or_default()
            .iter()
            .map(|row| row.folder.as_str())
            .collect();
        // Uncataloged stale folders count once each so kept skills never drop from the count.
        let uncataloged_full = self
            .effect_overrides
            .iter()
            .filter(|(folder, level)| {
                **level == EffectLevel::Full
                    && !cataloged.contains(folder.as_str())
                    && !is_other_related_override(folder, &other_folders)
                    && !cataloged
                        .iter()
                        .any(|known| is_folder_ancestor(folder.as_str(), known))
            })
            .count();
        catalog_kept + uncataloged_full
    }

    /// Overrides survive because stale folders simply match no path.
    fn invalidate_other_effect_catalog_if_stale(&mut self, game_dir: Option<&Path>) {
        if self.other_catalog_dir.as_deref() != game_dir {
            self.other_catalog = None;
            self.other_catalog_task = None;
            self.other_catalog_error = None;
            self.others_filter_key = None;
            self.others_filter_rows.clear();
        }
    }

    fn ensure_other_effect_catalog_loading(&mut self) {
        let game_dir = self.game_dir();
        self.invalidate_other_effect_catalog_if_stale(game_dir.as_deref());
        if self.other_catalog.is_some() || self.other_catalog_task.is_some() {
            return;
        }
        self.other_catalog_error = None;
        let (tx, rx) = mpsc::channel();
        self.other_catalog_task = Some(rx);
        self.other_catalog_dir.clone_from(&game_dir);
        let busy = CatalogThread::start(&self.catalog_threads);
        thread::spawn(move || {
            let _busy = busy;
            let result = load_other_effect_catalog(game_dir)
                .map(other_effect_catalog_rows)
                .map_err(|err| format!("{err:#}"));
            let _ = tx.send(result);
        });
    }

    fn poll_other_effect_catalog(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.other_catalog_task else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok(rows)) => {
                self.other_catalog_task = None;
                self.other_catalog = Some(rows);
            }
            Ok(Err(err)) => {
                self.other_catalog_task = None;
                self.other_catalog_error = Some(err);
            }
            Err(mpsc::TryRecvError::Empty) => {
                if self.show_effects_editor {
                    ctx.request_repaint_after(std::time::Duration::from_millis(33));
                }
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.other_catalog_task = None;
                self.other_catalog_error = Some("shared effect catalog task failed".to_string());
            }
        }
    }

    fn refresh_others_filter(&mut self) {
        let catalog_len = self.other_catalog.as_ref().map_or(0, Vec::len);
        let fresh = self
            .others_filter_key
            .as_ref()
            .is_some_and(|(query, catalog)| {
                *query == self.others_search && *catalog == catalog_len
            });
        if !fresh {
            let query = gui::search::SearchQuery::parse(&self.others_search);
            self.others_filter_rows = self
                .other_catalog
                .as_deref()
                .unwrap_or_default()
                .iter()
                .enumerate()
                .filter(|(_, row)| query.matches(&row.search_lower, &row.display_lower))
                .map(|(idx, _)| idx)
                .collect();
            self.others_filter_key = Some((self.others_search.clone(), catalog_len));
        }
    }

    /// Full via an exact entry or any covering parent.
    fn other_effect_level(&self, folder: &str) -> EffectLevel {
        self.effective_effect_level(folder)
    }

    /// Reducing under an inherited Full parent first expands it into explicit siblings.
    /// Nothing changes while a required catalog is missing.
    fn set_other_effect_level(&mut self, folder: &str, level: EffectLevel) -> bool {
        let folder = folder.to_ascii_lowercase();
        if level == EffectLevel::Full {
            self.effect_overrides.insert(folder, EffectLevel::Full);
            return true;
        }
        if !self.expand_effect_ancestors_for_removal(std::slice::from_ref(&folder)) {
            return false;
        }
        self.effect_overrides.remove(&folder);
        true
    }

    /// Returns false without changes when Reduced needs a missing catalog.
    fn apply_other_effect_level_to_filtered_rows(&mut self, level: EffectLevel) -> bool {
        self.refresh_others_filter();
        let catalog = self.other_catalog.as_deref().unwrap_or_default();
        let folders: Vec<String> = self
            .others_filter_rows
            .iter()
            .map(|&idx| catalog[idx].folder.clone())
            .collect();
        if level == EffectLevel::Full {
            for folder in folders {
                self.effect_overrides.insert(folder, level);
            }
        } else {
            if !self.expand_effect_ancestors_for_removal(&folders) {
                return false;
            }
            for folder in folders {
                self.effect_overrides.remove(&folder);
            }
        }
        true
    }

    /// Spans Skills and Others folders, since `supports` can cover both. Returns false
    /// without changes when a catalog is missing.
    fn expand_effect_ancestors_for_removal(&mut self, removal: &[String]) -> bool {
        if removal.is_empty() {
            return true;
        }
        self.invalidate_effect_catalogs_if_stale();
        let removal: Vec<String> = removal
            .iter()
            .map(|folder| folder.to_ascii_lowercase())
            .collect();
        let ancestors: Vec<String> = self
            .effect_ancestors_for_removal(&removal)
            .map(str::to_owned)
            .collect();
        if ancestors.is_empty() {
            return true;
        }
        for ancestor in &ancestors {
            if is_ground_effects_scope(ancestor) {
                if self.other_catalog.is_none() {
                    return false;
                }
            } else if self.effect_catalog.is_none() || self.other_catalog.is_none() {
                return false;
            }
        }
        let skill_catalog = self.effect_catalog.as_deref().unwrap_or_default();
        let other_catalog = self.other_catalog.as_deref().unwrap_or_default();
        for ancestor in ancestors {
            if !is_ground_effects_scope(&ancestor) {
                for folder in skill_catalog.iter().flat_map(|row| &row.folders) {
                    if !is_folder_equal_or_descendant(folder, &ancestor) {
                        continue;
                    }
                    if removal
                        .iter()
                        .any(|target| is_folder_equal_or_descendant(folder, target))
                    {
                        continue;
                    }
                    self.effect_overrides
                        .entry(folder.clone())
                        .or_insert(EffectLevel::Full);
                }
            }
            for folder in other_catalog.iter().map(|row| &row.folder) {
                if !is_folder_equal_or_descendant(folder, &ancestor) {
                    continue;
                }
                if removal
                    .iter()
                    .any(|target| is_folder_equal_or_descendant(folder, target))
                {
                    continue;
                }
                self.effect_overrides
                    .entry(folder.clone())
                    .or_insert(EffectLevel::Full);
            }
            self.effect_overrides.remove(&ancestor);
        }
        true
    }

    /// Folders unknown to both catalogs count under Skills.
    fn kept_original_other_effect_count(&self) -> usize {
        let catalog = self.other_catalog.as_deref().unwrap_or(&[]);
        if catalog.is_empty() || self.effect_overrides.is_empty() {
            return 0;
        }
        catalog
            .iter()
            .filter(|row| self.other_effect_level(&row.folder) == EffectLevel::Full)
            .count()
    }

    /// Overrides survive because stale keys resolve to no paths.
    fn invalidate_monster_catalog_if_stale(&mut self, game_dir: Option<&Path>) {
        if self.monster_catalog_dir.as_deref() != game_dir {
            self.monster_catalog = None;
            self.monster_catalog_task = None;
            self.monster_catalog_error = None;
            self.monsters_filter_key = None;
            self.monsters_filter_rows.clear();
        }
    }

    /// Runs on open and on every tab switch, so it also revalidates after a game dir change.
    fn ensure_active_effects_tab_loading(&mut self) {
        match self.effects_editor_tab {
            EffectsEditorTab::Skills | EffectsEditorTab::Others => {
                self.ensure_effect_catalog_loading();
                self.ensure_other_effect_catalog_loading();
            }
            EffectsEditorTab::Monsters => self.ensure_monster_catalog_loading(),
        }
    }

    /// Reads every monster metadata file, so it starts only when its tab is shown.
    fn ensure_monster_catalog_loading(&mut self) {
        let game_dir = self.game_dir();
        self.invalidate_monster_catalog_if_stale(game_dir.as_deref());
        if self.monster_catalog.is_some() || self.monster_catalog_task.is_some() {
            return;
        }
        self.monster_catalog_error = None;
        let (tx, rx) = mpsc::channel();
        self.monster_catalog_task = Some(rx);
        self.monster_catalog_dir.clone_from(&game_dir);
        let busy = CatalogThread::start(&self.catalog_threads);
        thread::spawn(move || {
            let _busy = busy;
            let result = load_monster_effect_catalog(game_dir)
                .map(monster_effect_catalog_rows)
                .map_err(|err| format!("{err:#}"));
            let _ = tx.send(result);
        });
    }

    fn poll_monster_catalog(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.monster_catalog_task else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok(rows)) => {
                self.monster_catalog_task = None;
                self.monster_catalog = Some(rows);
            }
            Ok(Err(err)) => {
                self.monster_catalog_task = None;
                self.monster_catalog_error = Some(err);
            }
            Err(mpsc::TryRecvError::Empty) => {
                // Gated on the whole editor so a load started before a tab switch still repaints.
                if self.show_effects_editor {
                    ctx.request_repaint_after(std::time::Duration::from_millis(33));
                }
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.monster_catalog_task = None;
                self.monster_catalog_error = Some("monster catalog task failed".to_string());
            }
        }
    }

    /// Depends only on the query, the catalog, and the unnamed checkbox. Hidden
    /// overridden rows surface through a hint instead.
    fn refresh_monsters_filter(&mut self) {
        let catalog_len = self.monster_catalog.as_ref().map_or(0, Vec::len);
        let fresh =
            self.monsters_filter_key
                .as_ref()
                .is_some_and(|(query, catalog, show_unnamed)| {
                    *query == self.monsters_search
                        && *catalog == catalog_len
                        && *show_unnamed == self.show_unnamed_monsters
                });
        if !fresh {
            let query = gui::search::SearchQuery::parse(&self.monsters_search);
            self.monsters_filter_rows = self
                .monster_catalog
                .as_deref()
                .unwrap_or_default()
                .iter()
                .enumerate()
                .filter(|(_, row)| {
                    (row.named || self.show_unnamed_monsters)
                        && query.matches(&row.search_lower, &row.display_lower)
                })
                .map(|(idx, _)| idx)
                .collect();
            self.monsters_filter_key = Some((
                self.monsters_search.clone(),
                catalog_len,
                self.show_unnamed_monsters,
            ));
        }
    }

    fn unnamed_monster_row_count(&self) -> usize {
        self.monster_catalog
            .as_deref()
            .unwrap_or_default()
            .iter()
            .filter(|row| !row.named)
            .count()
    }

    fn overridden_unnamed_monster_row_count(&self) -> usize {
        self.monster_catalog
            .as_deref()
            .unwrap_or_default()
            .iter()
            .filter(|row| {
                !row.named
                    && row
                        .monster_keys
                        .iter()
                        .any(|key| self.monster_overrides.contains_key(key))
            })
            .count()
    }

    fn apply_monster_level_to_filtered_rows(&mut self, level: EffectLevel) {
        self.refresh_monsters_filter();
        let catalog = self.monster_catalog.as_deref().unwrap_or_default();
        let keys: Vec<String> = self
            .monsters_filter_rows
            .iter()
            .flat_map(|&idx| catalog[idx].monster_keys.iter().cloned())
            .collect();
        for key in keys {
            if level == EffectLevel::Reduced {
                self.monster_overrides.remove(&key);
            } else {
                self.monster_overrides.insert(key, level);
            }
        }
    }

    fn monster_level_for_keys(&self, keys: &[String]) -> Option<EffectLevel> {
        let mut levels = keys
            .iter()
            .map(|key| self.monster_overrides.get(key).copied().unwrap_or_default());
        let first = levels.next()?;
        levels.all(|level| level == first).then_some(first)
    }

    /// Runs every repaint, so it stays linear. A row counts once, and uncataloged keys
    /// count once each.
    fn kept_original_monster_count(&self) -> usize {
        if self.monster_overrides.is_empty() {
            return 0;
        }
        let catalog = self.monster_catalog.as_deref().unwrap_or(&[]);
        let catalog_kept = catalog
            .iter()
            .filter(|row| {
                row.monster_keys
                    .iter()
                    .any(|key| self.monster_overrides.contains_key(key))
            })
            .count();
        let cataloged: HashSet<&str> = catalog
            .iter()
            .flat_map(|row| row.monster_keys.iter().map(String::as_str))
            .collect();
        let uncataloged_full = self
            .monster_overrides
            .iter()
            .filter(|(key, level)| {
                **level == EffectLevel::Full && !cataloged.contains(key.as_str())
            })
            .count();
        catalog_kept + uncataloged_full
    }
}

fn monster_effect_catalog_rows(entries: Vec<MonsterEffectCatalogEntry>) -> Vec<MonsterCatalogRow> {
    // Several families can share a name like "Daemon", so suffix the family.
    let mut display_counts: HashMap<String, usize> = HashMap::new();
    for entry in &entries {
        *display_counts
            .entry(entry.display.to_lowercase())
            .or_default() += 1;
    }
    entries
        .into_iter()
        .map(|entry| {
            let context = monster_context_suffix(&entry.derived_context);
            let search_lower = format!(
                "{} {} {} {} {}",
                entry.display,
                entry.family,
                entry.monster_keys.join(" "),
                entry.search_aliases.join(" "),
                entry.derived_context.join(" ")
            )
            .to_lowercase();
            let display_lower = entry.display.to_lowercase();
            let display = if display_counts.get(&display_lower).copied().unwrap_or(0) > 1 {
                format!("{} ({})", entry.display, entry.family)
            } else {
                entry.display
            };
            MonsterCatalogRow {
                hover: Arc::new(egui::RichText::new(hover_key_list(&entry.monster_keys))),
                monster_keys: entry.monster_keys,
                display_lower,
                display,
                search_lower,
                context,
                named: entry.named,
            }
        })
        .collect()
}

fn hover_key_list(keys: &[String]) -> String {
    use std::fmt::Write;
    const MAX_HOVER_KEYS: usize = 12;
    let mut hover = keys[..keys.len().min(MAX_HOVER_KEYS)].join("\n");
    if keys.len() > MAX_HOVER_KEYS {
        let _ = write!(hover, "\n… {} more", keys.len() - MAX_HOVER_KEYS);
    }
    hover
}

/// Caps the visible context. The full set stays searchable.
fn monster_context_suffix(context: &[String]) -> Option<String> {
    if context.is_empty() {
        return None;
    }
    let mut suffix = context[..context.len().min(2)].join(" / ");
    if context.len() > 2 {
        suffix.push_str(" …");
    }
    Some(suffix)
}

fn effect_skill_catalog_rows(entries: Vec<EffectSkillCatalogEntry>) -> Vec<EffectFolderRow> {
    entries
        .into_iter()
        .map(|entry| {
            let search_lower = format!(
                "{} {} {} {}",
                entry.display.to_lowercase(),
                entry.active_skill_id,
                entry.action_type.to_lowercase(),
                entry.folders.join(" ")
            );
            let hover = format!(
                "{}\n{}\n{}",
                entry.active_skill_id,
                entry.action_type,
                entry.folders.join("\n")
            );
            EffectFolderRow {
                hover: Arc::new(egui::RichText::new(hover)),
                folders: entry.folders,
                display_lower: entry.display.to_lowercase(),
                display: entry.display,
                search_lower,
            }
        })
        .collect()
}

/// Folders are lowercase relative paths, so a byte comparison is enough.
fn is_folder_ancestor(ancestor: &str, path: &str) -> bool {
    path.len() > ancestor.len()
        && path.starts_with(ancestor)
        && path.as_bytes().get(ancestor.len()) == Some(&b'/')
}

fn is_folder_ancestor_ignore_case(ancestor: &str, path: &str) -> bool {
    let (path, ancestor) = (path.as_bytes(), ancestor.as_bytes());
    path.len() > ancestor.len()
        && path[ancestor.len()] == b'/'
        && path[..ancestor.len()].eq_ignore_ascii_case(ancestor)
}

fn is_folder_equal_or_descendant(path: &str, ancestor: &str) -> bool {
    path == ancestor || is_folder_ancestor(ancestor, path)
}

/// Never assigned to skills, so expanding these needs only the Others catalog.
fn is_ground_effects_scope(folder: &str) -> bool {
    let top = folder.split('/').next().unwrap_or("");
    ["ground_effects", "ground_effects_v2", "ground_effects_v3"]
        .iter()
        .any(|scope| top.eq_ignore_ascii_case(scope))
}

/// Equal to, above, or below an Others folder. Empty lists claim nothing.
fn is_other_related_override(folder: &str, other_folders: &[&str]) -> bool {
    !other_folders.is_empty()
        && other_folders.iter().any(|other| {
            *other == folder
                || is_folder_ancestor(other, folder)
                || is_folder_ancestor(folder, other)
        })
}

fn other_effect_catalog_rows(entries: Vec<OtherEffectCatalogEntry>) -> Vec<OtherEffectRow> {
    entries
        .into_iter()
        .map(|entry| {
            let folder = entry.folder.to_ascii_lowercase();
            let search_lower = format!("{} {folder}", entry.display).to_lowercase();
            OtherEffectRow {
                display_lower: entry.display.to_lowercase(),
                display: entry.display,
                search_lower,
                hover: Arc::new(egui::RichText::new(format!(
                    "metadata/effects/spells/{folder}"
                ))),
                folder,
            }
        })
        .collect()
}

fn atlas_catalog_rows(nodes: &[AtlasNode]) -> Vec<AtlasRow> {
    nodes
        .iter()
        .map(|node| {
            let also = node.also.join(", ");
            AtlasRow {
                name_lower: node.name.to_lowercase(),
                also_lower: also.to_lowercase(),
                id: node.id.clone(),
                name: node.name.clone(),
                also,
            }
        })
        .collect()
}

fn mtx_folder_listed(folder: &str, portals: bool) -> bool {
    portals || !folder.starts_with("town_portals/")
}

fn mtx_catalog_rows(entries: &[MtxCatalogEntry]) -> Vec<MtxRow> {
    entries
        .iter()
        .map(|entry| MtxRow {
            search_lower: format!("{} {} {}", entry.display, entry.context, entry.folder)
                .to_lowercase(),
            display_lower: entry.display.to_lowercase(),
            folder: entry.folder.clone(),
            display: entry.display.clone(),
            context: entry.context.clone(),
            file_words: entry.file_words.clone(),
            hover: Arc::new(egui::RichText::new(format!("{MTX_PREFIX}{}", entry.folder))),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_poe2smoother::patches::{IconColor, IconShape, IconSize, MarkerIcon};

    fn patched_status(game_dir: PathBuf) -> AppStatus {
        AppStatus {
            index_path: game_dir.join("Bundles2/_.index.bin"),
            index_display_path: "Bundles2/_.index.bin".to_string(),
            game_dir,
            install_layout: tiny_poe2smoother::install::InstallLayout::LooseBundles,
            indexed_paths: 1,
            backup_path: PathBuf::from("test-backup.bak"),
            has_backup: true,
            patch_state: tiny_poe2smoother::app::PatchState::Patched,
            backup_owner: None,
            mtx_catalog: Vec::new(),
            atlas_nodes: Ok(Vec::new()),
        }
    }

    fn finish_status_task(app: &mut GuiApp) {
        // Wait for the real worker, then feed its result through normal UI polling.
        let result = app
            .task
            .take()
            .expect("status task should have started")
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("status task should finish");
        let (tx, rx) = mpsc::channel();
        tx.send(result).unwrap();
        app.task = Some(rx);
        app.poll_task(&egui::Context::default());
        assert!(!app.is_busy());
    }

    #[test]
    fn autodetect_ignores_stale_textbox_and_replaces_it_on_success() {
        let mut app = GuiApp {
            game_dir_input: "deleted-install".to_string(),
            status_loader: |path| {
                assert_eq!(path, None);
                Ok(patched_status(PathBuf::from("detected-steam-install")))
            },
            ..GuiApp::default()
        };

        app.spawn_autodetect();
        finish_status_task(&mut app);

        assert_eq!(app.game_dir_input, "detected-steam-install");
        assert_eq!(
            app.status.unwrap().game_dir,
            PathBuf::from("detected-steam-install")
        );
    }

    #[test]
    fn apply_message_starts_with_the_gears_note() {
        let mut app = GuiApp::default();
        let (tx, rx) = mpsc::channel();
        let report = ApplyReport {
            game_dir: PathBuf::from("game"),
            changed_files: 2,
            touched_paths: Vec::new(),
            backup_path: PathBuf::from("poe2.bak"),
            gears_note: Some("Gears note."),
        };
        tx.send(TaskResult::Apply {
            result: Ok(report),
            status: Ok(patched_status(PathBuf::from("game"))),
        })
        .unwrap();
        app.task = Some(rx);

        app.poll_task(&egui::Context::default());

        assert!(
            app.message.starts_with("Gears note. Applied."),
            "{}",
            app.message
        );
        assert!(matches!(app.message_kind, MessageKind::Info));
    }

    #[test]
    fn applied_settings_follow_apply_and_restore() {
        let finish = |app: &mut GuiApp, result| {
            let (tx, rx) = mpsc::channel();
            tx.send(result).unwrap();
            app.task = Some(rx);
            app.poll_task(&egui::Context::default());
        };
        let apply = |ok: bool| TaskResult::Apply {
            result: if ok {
                Ok(ApplyReport {
                    game_dir: PathBuf::from("game"),
                    changed_files: 1,
                    touched_paths: Vec::new(),
                    backup_path: PathBuf::from("poe2.bak"),
                    gears_note: None,
                })
            } else {
                Err("disk full".to_string())
            },
            status: Ok(patched_status(PathBuf::from("game"))),
        };
        let changed = applied::has_unapplied_changes;

        let mut app = GuiApp {
            status: Some(patched_status(PathBuf::from("game"))),
            ..GuiApp::default()
        };
        assert!(!changed(&app), "unknown before the first Apply");

        app.applying = Some(AppliedSettings::of(&app));
        finish(&mut app, apply(true));
        assert!(!changed(&app));
        app.selected_patches.insert(PatchId::Shadow);
        assert!(changed(&app));

        // Saved as text, so the numbers must read back exactly.
        let mut storage = TestStorage::default();
        app.minimap.reveal = 0.37;
        app.atlas.nodes.insert("Test".to_string());
        app.applied = Some(AppliedSettings::of(&app));
        eframe::set_value(&mut storage, PREFS_KEY, &app.prefs());
        let reopened = GuiApp::new(Some(&storage));
        assert!(!changed(&GuiApp {
            status: app.status.clone(),
            ..reopened
        }));
        app.selected_patches.remove(&PatchId::Shadow);
        assert!(changed(&app));

        let reopened = GuiApp::from_prefs(app.prefs());
        assert!(!changed(&reopened), "no install found yet");
        let reopened = GuiApp {
            status: app.status.take(),
            ..reopened
        };
        assert!(changed(&reopened));
        app.status = reopened.status;

        app.applying = Some(AppliedSettings::of(&app));
        finish(&mut app, apply(false));
        assert!(changed(&app), "a failed Apply changes nothing");

        let mut old_version = app.prefs();
        old_version.applied = None;
        let mut updated = GuiApp {
            status: app.status.clone(),
            ..GuiApp::from_prefs(old_version)
        };
        assert!(!changed(&updated));
        updated.selected_patches.insert(PatchId::Particles);
        assert!(changed(&updated), "the first change after an update shows");

        let restored = TaskResult::Restore {
            result: Ok(RestoreReport {
                game_dir: PathBuf::from("game"),
                restored_files: 1,
                backup_removed: true,
            }),
            status: Ok(patched_status(PathBuf::from("game"))),
        };
        finish(&mut app, restored);
        assert!(app.applied.is_none());
    }

    #[test]
    fn failed_autodetect_clears_stale_status_and_preserves_textbox() {
        let mut app = GuiApp {
            game_dir_input: "deleted-install".to_string(),
            status: Some(patched_status(PathBuf::from("deleted-install"))),
            status_loader: |path| {
                assert_eq!(path, None);
                anyhow::bail!("could not autodetect install")
            },
            ..GuiApp::default()
        };

        app.spawn_autodetect();
        assert!(app.status.is_none());
        finish_status_task(&mut app);

        assert!(app.status.is_none());
        assert_eq!(app.message, "could not autodetect install");
        assert_eq!(app.game_dir_input, "deleted-install");
    }

    #[test]
    fn dropped_catalog_task_keeps_the_gate_until_its_thread_ends() {
        let mut app = GuiApp::default();
        let busy = CatalogThread::start(&app.catalog_threads);
        app.catalog_task = None;
        assert!(app.catalogs_loading());
        drop(busy);
        assert!(!app.catalogs_loading());
    }

    #[test]
    fn browse_loads_custom_install_status_needed_for_restore() {
        let mut app = GuiApp {
            status_loader: |path| {
                assert_eq!(path, Some(PathBuf::from("custom-install")));
                Ok(patched_status(path.unwrap()))
            },
            ..GuiApp::default()
        };

        app.select_game_dir(Path::new("custom-install"));
        finish_status_task(&mut app);

        assert_eq!(app.game_dir_input, "custom-install");
        assert!(app.status.as_ref().unwrap().patch_state.can_restore());
    }

    fn app_with_lists_for(install: &str) -> GuiApp {
        GuiApp {
            game_dir_input: install.to_string(),
            effect_catalog: Some(Vec::new()),
            effect_catalog_dir: Some(PathBuf::from(install)),
            other_catalog: Some(Vec::new()),
            other_catalog_dir: Some(PathBuf::from(install)),
            monster_catalog: Some(Vec::new()),
            monster_catalog_dir: Some(PathBuf::from(install)),
            status_loader: |path| Ok(patched_status(path.unwrap())),
            ..GuiApp::default()
        }
    }

    #[test]
    fn choosing_another_install_drops_lists_from_the_old_one() {
        let mut app = app_with_lists_for("install-a");
        app.select_game_dir(Path::new("install-b"));
        assert!(app.effect_catalog.is_none());
        assert!(app.other_catalog.is_none());
        assert!(app.monster_catalog.is_none());
        finish_status_task(&mut app);
        assert_eq!(app.game_dir_input, "install-b");
    }

    #[test]
    fn autodetect_finding_another_install_drops_lists_from_the_old_one() {
        let mut app = GuiApp {
            status_loader: |_| Ok(patched_status(PathBuf::from("detected-install"))),
            ..app_with_lists_for("install-a")
        };
        app.spawn_autodetect();
        assert!(app.effect_catalog.is_some());
        finish_status_task(&mut app);
        assert!(app.effect_catalog.is_none());
        assert!(app.other_catalog.is_none());
        assert!(app.monster_catalog.is_none());
    }

    #[test]
    fn status_refresh_for_the_same_install_keeps_lists() {
        let mut app = app_with_lists_for("install-a");
        app.apply_status(patched_status(PathBuf::from("install-a")));
        assert!(app.effect_catalog.is_some());
        assert!(app.other_catalog.is_some());
        assert!(app.monster_catalog.is_some());
    }

    #[test]
    fn validation_uses_typed_path_and_clears_stale_status_on_failure() {
        let mut app = GuiApp {
            game_dir_input: "  invalid-custom-install  ".to_string(),
            status: Some(patched_status(PathBuf::from("previous-install"))),
            status_loader: |path| {
                assert_eq!(path, Some(PathBuf::from("invalid-custom-install")));
                anyhow::bail!("invalid install")
            },
            ..GuiApp::default()
        };

        app.spawn_status();
        assert!(app.status.is_none());
        finish_status_task(&mut app);

        assert!(app.status.is_none());
        assert_eq!(app.message, "invalid install");
        assert_eq!(app.game_dir_input, "  invalid-custom-install  ");
    }

    #[test]
    fn copy_as_path_quotes_are_ignored() {
        let quoted = |windows: &'static str, other: &'static str| {
            Some(if cfg!(windows) { windows } else { other })
        };
        for (input, expected) in [
            (
                r#""D:\Games\Path of Exile 2""#,
                quoted(r"D:\Games\Path of Exile 2", r#""D:\Games\Path of Exile 2""#),
            ),
            (
                "  \"D:\\PoE2\u{3000}\"  ",
                quoted("D:\\PoE2\u{3000}", "\"D:\\PoE2\u{3000}\""),
            ),
            (r"D:\PoE2", Some(r"D:\PoE2")),
            ("\u{a0}D:\\PoE2\u{3000}\t\r\n", Some(r"D:\PoE2")),
            (r#""""#, if cfg!(windows) { None } else { Some(r#""""#) }),
            (r#"""#, Some(r#"""#)),
        ] {
            let app = GuiApp {
                game_dir_input: input.to_string(),
                ..GuiApp::default()
            };
            assert_eq!(app.game_dir(), expected.map(PathBuf::from), "{input}");
        }
    }

    #[test]
    fn prefs_restore_valid_patch_names_and_ignore_unknown_entries() {
        let app = GuiApp::from_prefs(GuiPrefs {
            game_dir_input: r"D:\SteamLibrary\steamapps\common\Path of Exile 2".to_string(),
            selected_patches: vec!["fog".to_string(), "unknown".to_string()],
            zoom: 9.0,
            color_mods: Vec::new(),
            effect_skills: Vec::new(),
            monster_effects: Vec::new(),
            ..GuiPrefs::default()
        });

        assert_eq!(
            app.game_dir_input,
            r"D:\SteamLibrary\steamapps\common\Path of Exile 2"
        );
        assert_eq!(app.selected_patches, HashSet::from([PatchId::Atmosphere]));
        assert!(app.options.enabled(PatchId::Atmosphere, "fog"));
        assert!(!app.options.enabled(PatchId::Atmosphere, "rain"));
        assert_eq!(app.zoom, 2.8);
        assert_eq!(app.color_mods, default_color_mods());
    }

    #[test]
    fn prefs_with_only_removed_patch_names_keep_the_migrated_selection() {
        let app = GuiApp::from_prefs(GuiPrefs {
            selected_patches: vec!["env-particles".to_string(), "clouds".to_string()],
            zoom: 2.4,
            ..GuiPrefs::default()
        });
        assert_eq!(
            app.selected_patches,
            HashSet::from([PatchId::Atmosphere, PatchId::PostProcess])
        );
        assert!(app.options.any_enabled(PatchId::Atmosphere));
        assert!(app.options.enabled(PatchId::Atmosphere, "area"));
    }

    #[test]
    fn old_bloom_only_atmosphere_prefs_can_still_apply() {
        let mut options = PatchOptions::default();
        for option in patch_options(PatchId::Atmosphere) {
            options.set(PatchId::Atmosphere, option.key, false);
        }
        for saved in [&["atmosphere"][..], &["atmosphere", "post-process"]] {
            let app = GuiApp::from_prefs(GuiPrefs {
                selected_patches: saved.iter().map(ToString::to_string).collect(),
                options: options.clone(),
                zoom: 2.4,
                ..GuiPrefs::default()
            });
            assert_eq!(
                app.selected_patches,
                HashSet::from([PatchId::PostProcess]),
                "{saved:?}"
            );
            assert!(app.patch_request().is_ok(), "{saved:?}");
        }
    }

    #[test]
    fn bloom_only_screen_filters_without_a_version_can_still_apply() {
        let mut options = PatchOptions::default();
        for key in ["vignette", "depth_of_field", "desaturation"] {
            options.set(PatchId::PostProcess, key, false);
        }
        let app = GuiApp::from_prefs(GuiPrefs {
            selected_patches: vec!["post-process".to_string()],
            options,
            zoom: 2.4,
            ..GuiPrefs::default()
        });
        assert_eq!(app.selected_patches, HashSet::from([PatchId::PostProcess]));
        assert!(app.options.enabled(PatchId::PostProcess, "bloom"));
        assert!(app.patch_request().is_ok());
    }

    #[test]
    fn unselected_screen_filters_stay_unselected_after_a_restart() {
        let mut app = GuiApp::from_prefs(GuiPrefs {
            selected_patches: vec!["atmosphere".to_string()],
            zoom: 2.4,
            ..GuiPrefs::default()
        });
        assert!(app.selected_patches.contains(&PatchId::PostProcess));
        app.selected_patches.remove(&PatchId::PostProcess);
        let restored = GuiApp::from_prefs(app.prefs());
        assert_eq!(
            restored.selected_patches,
            HashSet::from([PatchId::Atmosphere])
        );
        assert_eq!(restored.options, app.options);
    }

    #[test]
    fn cleared_selection_and_options_survive_a_restart() {
        let mut options = PatchOptions::default();
        options.set(PatchId::Light, "player_light", false);
        let app = GuiApp::from_prefs(GuiPrefs {
            options: options.clone(),
            zoom: 2.4,
            ..GuiPrefs::default()
        });
        assert!(app.selected_patches.is_empty());
        assert_eq!(app.options, options);
    }

    #[test]
    fn unknown_only_saved_names_fall_back_to_the_first_profile() {
        let app = GuiApp::from_prefs(GuiPrefs {
            selected_patches: vec!["zero-effects".to_string()],
            zoom: 2.4,
            ..GuiPrefs::default()
        });
        assert_eq!(app.active_profile(), Some(0));
    }

    #[test]
    fn prefs_round_trip_options_minimap_and_category() {
        let mut app = GuiApp::default();
        app.options.set(PatchId::Light, "player_light", false);
        app.minimap.reveal = 0.5;
        app.monster_icons.magic = MarkerIcon {
            size: IconSize::Medium,
            color: IconColor::Cyan,
            shape: IconShape::Moon,
        };
        app.object_icons.essences.size = IconSize::Large;
        app.object_icons.exits.shape = IconShape::Kite;
        app.active_group = 3;
        let restored = GuiApp::from_prefs(app.prefs());
        assert_eq!(restored.options, app.options);
        assert_eq!(restored.minimap, app.minimap);
        assert_eq!(restored.monster_icons, app.monster_icons);
        assert_eq!(restored.object_icons, app.object_icons);
        assert_eq!(restored.active_group, 3);
        assert_eq!(restored.selected_patches, app.selected_patches);
    }

    #[test]
    fn saved_lighting_with_every_option_off_loads_unselected() {
        let mut options = PatchOptions::default();
        for option in patch_options(PatchId::Light) {
            options.set(PatchId::Light, option.key, false);
        }
        let app = GuiApp::from_prefs(GuiPrefs {
            version: SAVED_SETTINGS_VERSION,
            selected_patches: vec!["light".to_string(), "camera".to_string()],
            options,
            zoom: 2.4,
            ..GuiPrefs::default()
        });
        assert!(!app.selected_patches.contains(&PatchId::Light));
        assert!(app.selected_patches.contains(&PatchId::Camera));
    }

    #[test]
    fn old_saved_category_opens_the_matching_group() {
        let app = GuiApp::from_prefs(GuiPrefs {
            active_category: 4,
            zoom: 2.4,
            ..GuiPrefs::default()
        });
        assert_eq!(gui::settings::GROUPS[app.active_group].key, "sound");
        assert_eq!(app.prefs().active_group, "sound");
    }

    #[test]
    fn preset_switch_reports_changes_and_undo_restores() {
        let mut app = GuiApp::default();
        let before_selected = app.selected_patches.clone();
        let before_options = app.options.clone();
        app.apply_preset(1);
        let change = app.preset_change.as_ref().unwrap();
        assert_eq!(change.text, "Balanced turned on 8 settings");
        app.undo_preset();
        assert!(app.preset_change.is_none());
        assert_eq!(app.selected_patches, before_selected);
        assert_eq!(app.options, before_options);
    }

    #[test]
    fn applying_a_profile_replaces_selection_and_options() {
        let mut app = GuiApp::default();
        app.selected_patches.insert(PatchId::Camera);
        app.options.set(PatchId::PostProcess, "bloom", false);
        assert_eq!(app.active_profile(), None);

        let performance = &all_profiles()[2];
        app.apply_profile(performance);
        assert_eq!(app.active_profile(), Some(2));
        assert!(!app.selected_patches.contains(&PatchId::Camera));
        assert!(app.options.enabled(PatchId::PostProcess, "bloom"));
    }

    #[test]
    fn patch_request_rejects_patches_with_every_option_off() {
        let mut app = GuiApp {
            selected_patches: HashSet::from([PatchId::PostProcess]),
            ..GuiApp::default()
        };
        for key in ["vignette", "depth_of_field", "desaturation", "bloom"] {
            app.options.set(PatchId::PostProcess, key, false);
        }
        let err = app.patch_request().unwrap_err();
        assert!(err.contains("Remove screen filters"), "{err}");

        app.options.set(PatchId::PostProcess, "vignette", true);
        let request = app.patch_request().unwrap();
        assert_eq!(request.params.options, app.options);
        assert_eq!(request.params.minimap, app.minimap);
        assert_eq!(request.params.monster_icons, app.monster_icons);
        assert_eq!(request.params.object_icons, app.object_icons);
    }

    #[test]
    fn prefs_merge_saved_color_mods_with_defaults() {
        let saved = vec![ColorModEntry {
            stat_id: "map_monsters_damage_+%".to_string(),
            color: [1, 2, 3],
            enabled: false,
        }];
        let app = GuiApp::from_prefs(GuiPrefs {
            game_dir_input: String::new(),
            selected_patches: vec!["fog".to_string()],
            zoom: 2.4,
            color_mods: saved,
            effect_skills: Vec::new(),
            monster_effects: Vec::new(),
            ..GuiPrefs::default()
        });

        let edited = app
            .color_mods
            .iter()
            .find(|entry| entry.stat_id == "map_monsters_damage_+%")
            .unwrap();
        assert_eq!(edited.color, [1, 2, 3]);
        assert!(!edited.enabled);
        // Defaults the user never saw are appended.
        assert_eq!(app.color_mods.len(), default_color_mods().len());
    }

    #[test]
    fn prefs_round_trip_effect_skill_overrides_and_drop_reduced_entries() {
        let app = GuiApp::from_prefs(GuiPrefs {
            game_dir_input: String::new(),
            selected_patches: vec!["fog".to_string()],
            zoom: 2.4,
            color_mods: Vec::new(),
            effect_skills: vec![
                EffectSkillOverride {
                    folder: "arc_02".to_string(),
                    level: EffectLevel::Reduced,
                },
                EffectSkillOverride {
                    folder: "fireball".to_string(),
                    level: EffectLevel::Full,
                },
            ],
            monster_effects: Vec::new(),
            ..GuiPrefs::default()
        });

        assert_eq!(
            app.effect_overrides.get("fireball"),
            Some(&EffectLevel::Full)
        );
        assert!(!app.effect_overrides.contains_key("arc_02"));

        assert_eq!(
            app.prefs().effect_skills,
            vec![EffectSkillOverride {
                folder: "fireball".to_string(),
                level: EffectLevel::Full,
            }]
        );
    }

    #[derive(Default)]
    struct TestStorage {
        values: HashMap<String, String>,
    }

    impl eframe::Storage for TestStorage {
        fn get_string(&self, key: &str) -> Option<String> {
            self.values.get(key).cloned()
        }

        fn set_string(&mut self, key: &str, value: String) {
            self.values.insert(key.to_string(), value);
        }

        fn remove_string(&mut self, key: &str) {
            self.values.remove(key);
        }

        fn flush(&mut self) {}
    }

    #[test]
    fn legacy_effect_level_pref_deserializes_to_default() {
        let old_level = concat!("hid", "den");
        let mut storage = TestStorage::default();
        eframe::set_value(
            &mut storage,
            PREFS_KEY,
            &GuiPrefs {
                game_dir_input: String::new(),
                selected_patches: vec!["fog".to_string()],
                zoom: 2.4,
                color_mods: Vec::new(),
                effect_skills: vec![EffectSkillOverride {
                    folder: "fireball".to_string(),
                    level: EffectLevel::Reduced,
                }],
                monster_effects: Vec::new(),
                ..GuiPrefs::default()
            },
        );
        let saved = storage.values.get_mut(PREFS_KEY).unwrap();
        *saved = saved.replace("reduced", old_level);

        let prefs = eframe::get_value::<GuiPrefs>(&storage, PREFS_KEY).unwrap();
        assert_eq!(prefs.effect_skills[0].level, EffectLevel::Reduced);
        let app = GuiApp::from_prefs(prefs);
        assert!(app.effect_overrides.is_empty());
        assert!(app.prefs().effect_skills.is_empty());
    }

    fn mtx_app(folders: &[&str]) -> GuiApp {
        let entries: Vec<_> = folders
            .iter()
            .map(|folder| MtxCatalogEntry {
                folder: folder.to_string(),
                display: folder.to_string(),
                context: String::new(),
                file_words: String::new(),
            })
            .collect();
        GuiApp {
            mtx_catalog: mtx_catalog_rows(&entries),
            ..GuiApp::default()
        }
    }

    #[test]
    fn prefs_with_the_removed_game_icon_choice_still_load() {
        let mut prefs = GuiPrefs {
            selected_patches: vec!["monster-icons".to_string(), "object-icons".to_string()],
            ..GuiPrefs::default()
        };
        prefs.monster_icons.rare = MarkerIcon {
            size: IconSize::Small,
            color: IconColor::Cyan,
            shape: IconShape::Moon,
        };
        prefs.object_icons.ritual = MarkerIcon {
            size: IconSize::Medium,
            color: IconColor::Green,
            shape: IconShape::Kite,
        };
        let mut storage = TestStorage::default();
        eframe::set_value(&mut storage, PREFS_KEY, &prefs);
        let saved = storage.values.get_mut(PREFS_KEY).unwrap();
        for look in ["rare:(size:Small", "ritual:(size:Medium"] {
            assert!(saved.contains(look), "{look}");
            let (name, rest) = look.split_once(":(").unwrap();
            *saved = saved.replace(look, &format!("{name}:(game:true,{rest}"));
        }
        assert_eq!(saved.matches("game:true").count(), 2);

        let loaded = eframe::get_value::<GuiPrefs>(&storage, PREFS_KEY).unwrap();
        let request = GuiApp::from_prefs(loaded).patch_request().unwrap();
        assert_eq!(request.params.monster_icons, prefs.monster_icons);
        assert_eq!(request.params.object_icons, prefs.object_icons);
    }

    #[test]
    fn prefs_saved_before_a_marker_kind_existed_load_its_default() {
        let mut prefs = GuiPrefs {
            selected_patches: vec!["object-icons".to_string()],
            ..GuiPrefs::default()
        };
        prefs.object_icons.ritual = MarkerIcon {
            size: IconSize::Medium,
            color: IconColor::Green,
            shape: IconShape::Kite,
        };
        let mut storage = TestStorage::default();
        eframe::set_value(&mut storage, PREFS_KEY, &prefs);
        let saved = storage.values.get_mut(PREFS_KEY).unwrap();
        for added in [
            "supplies:(size:Large,color:Green,shape:Square),",
            "vaal_beacons:(size:Small,color:Red,shape:Cross),",
            "boss_rooms:(size:Large,color:Red,shape:UpsideDownHouse),",
            "landmarks:(size:Small,color:Cyan,shape:UpsideDownHouse),",
        ] {
            assert!(saved.contains(added), "{saved}");
            *saved = saved.replace(added, "");
        }

        let loaded = eframe::get_value::<GuiPrefs>(&storage, PREFS_KEY).unwrap();
        let request = GuiApp::from_prefs(loaded).patch_request().unwrap();
        assert_eq!(
            request.params.object_icons.ritual,
            prefs.object_icons.ritual
        );
        for (kind, on) in [
            (ObjectKind::Supplies, true),
            (ObjectKind::VaalBeacons, true),
            (ObjectKind::BossRooms, true),
            (ObjectKind::Landmarks, false),
        ] {
            assert_eq!(
                request.params.object_icons.get(kind),
                ObjectIconStyle::DEFAULT.get(kind)
            );
            assert_eq!(
                request
                    .params
                    .options
                    .enabled(PatchId::ObjectIcons, kind.key()),
                on
            );
        }
    }

    #[test]
    fn prefs_round_trip_kept_mtx_and_load_without_the_field() {
        let app = GuiApp::from_prefs(GuiPrefs {
            zoom: 2.4,
            kept_mtx: vec!["Misc/Uniques/BerekTheTaming".to_string()],
            ..GuiPrefs::default()
        });
        assert_eq!(app.prefs().kept_mtx, ["misc/uniques/berekthetaming"]);

        let mut storage = TestStorage::default();
        eframe::set_value(&mut storage, PREFS_KEY, &GuiPrefs::default());
        let saved = storage.values.get_mut(PREFS_KEY).unwrap();
        assert!(saved.contains("kept_mtx"));
        *saved = saved.replace(",kept_mtx:[]", "");
        assert!(!saved.contains("kept_mtx"));

        let prefs = eframe::get_value::<GuiPrefs>(&storage, PREFS_KEY).unwrap();
        assert!(prefs.kept_mtx.is_empty());
    }

    #[test]
    fn prefs_round_trip_atlas_nodes_and_load_the_defaults_without_the_field() {
        let app = GuiApp {
            selected_patches: HashSet::from([PatchId::AtlasNodes]),
            atlas: AtlasHighlight {
                nodes: BTreeSet::from(["Breach".to_string()]),
                color: IconColor::Yellow,
            },
            ..GuiApp::default()
        };
        let restored = GuiApp::from_prefs(app.prefs());
        assert_eq!(restored.atlas, app.atlas);
        assert_eq!(restored.patch_request().unwrap().params.atlas, app.atlas);

        let mut storage = TestStorage::default();
        eframe::set_value(&mut storage, PREFS_KEY, &app.prefs());
        let saved = storage.values.get_mut(PREFS_KEY).unwrap();
        let field = "atlas:(nodes:[\"Breach\"],color:Yellow),";
        assert!(saved.contains(field), "{saved}");
        *saved = saved.replace(field, "");
        let prefs = eframe::get_value::<GuiPrefs>(&storage, PREFS_KEY).unwrap();
        assert_eq!(prefs.atlas, AtlasHighlight::default());
        assert_eq!(prefs.atlas.nodes.len(), 4);
    }

    #[test]
    fn patch_request_rejects_atlas_highlight_without_nodes() {
        let mut app = GuiApp {
            selected_patches: HashSet::from([PatchId::AtlasNodes]),
            ..GuiApp::default()
        };
        assert!(app.patch_request().is_ok());
        app.atlas.nodes.clear();
        let err = app.patch_request().unwrap_err();
        assert!(err.contains("no nodes are picked"), "{err}");
        app.selected_patches = HashSet::from([PatchId::Shadow]);
        assert!(app.patch_request().is_ok());
    }

    #[test]
    fn patch_request_embeds_kept_mtx_in_a_stable_order() {
        let mut app = mtx_app(&["spells/b", "spells/a", "spells/c"]);
        app.selected_patches = HashSet::from([PatchId::MtxSoft]);
        app.kept_mtx.insert("spells/b".to_string());
        app.kept_mtx.insert("spells/a".to_string());

        let request = app.patch_request().unwrap();

        assert_eq!(request.params.kept_mtx, ["spells/a", "spells/b"]);
    }

    #[test]
    fn patch_request_rejects_mtx_with_every_listed_row_kept() {
        let mut app = mtx_app(&["spells/a", "town_portals/blue"]);
        app.selected_patches = HashSet::from([PatchId::MtxSoft]);
        app.kept_mtx.insert("spells/a".to_string());
        assert!(app.every_mtx_kept());
        assert!(
            app.patch_request()
                .unwrap_err()
                .contains("every MTX is kept")
        );

        app.options.set(PatchId::MtxSoft, "town_portals", true);
        assert!(app.patch_request().is_ok());

        app.options.set(PatchId::MtxSoft, "town_portals", false);
        app.selected_patches = HashSet::from([PatchId::Shadow]);
        assert!(app.patch_request().is_ok());
    }

    #[test]
    fn patch_request_does_not_block_mtx_before_the_list_loads() {
        let app = GuiApp {
            selected_patches: HashSet::from([PatchId::MtxSoft]),
            ..GuiApp::default()
        };
        assert!(!app.every_mtx_kept());
        assert!(app.patch_request().is_ok());
    }

    #[test]
    fn mtx_portal_rows_are_listed_only_when_portals_are_stripped() {
        let mut app = mtx_app(&["spells/a", "town_portals/blue"]);
        app.kept_mtx.insert("town_portals/blue".to_string());
        app.kept_mtx.insert("removed/by_a_patch".to_string());

        app.refresh_mtx_filter();
        assert_eq!(app.mtx_filter_rows, [0]);
        assert_eq!(app.kept_original_mtx_count(), 0);

        app.options.set(PatchId::MtxSoft, "town_portals", true);
        app.refresh_mtx_filter();
        assert_eq!(app.mtx_filter_rows, [0, 1]);
        assert_eq!(app.kept_original_mtx_count(), 1);
    }

    #[test]
    fn hidden_portal_rows_stay_saved_but_leave_the_request() {
        let mut app = mtx_app(&["spells/a", "town_portals/blue"]);
        app.selected_patches = HashSet::from([PatchId::MtxSoft]);
        app.kept_mtx.insert("town_portals/blue".to_string());
        app.kept_mtx.insert("removed/by_a_patch".to_string());

        let request = app.patch_request().unwrap();
        assert_eq!(request.params.kept_mtx, ["removed/by_a_patch"]);
        assert_eq!(
            app.prefs().kept_mtx,
            ["removed/by_a_patch", "town_portals/blue"]
        );

        app.options.set(PatchId::MtxSoft, "town_portals", true);
        let request = app.patch_request().unwrap();
        assert_eq!(
            request.params.kept_mtx,
            ["removed/by_a_patch", "town_portals/blue"]
        );
    }

    #[test]
    fn kept_rows_stay_in_the_request_before_the_list_loads() {
        let mut app = GuiApp {
            selected_patches: HashSet::from([PatchId::MtxSoft]),
            ..GuiApp::default()
        };
        app.kept_mtx.insert("spells/a".to_string());

        assert_eq!(app.patch_request().unwrap().params.kept_mtx, ["spells/a"]);
    }

    #[test]
    fn mtx_search_finds_file_words_and_ranks_name_matches_first() {
        let entry = |folder: &str, file_words: &str| MtxCatalogEntry {
            folder: folder.to_string(),
            display: folder.to_string(),
            context: String::new(),
            file_words: file_words.to_string(),
        };
        let mut app = GuiApp {
            mtx_catalog: mtx_catalog_rows(&[
                entry("misc/uniques/berekthetaming", "addon fire twister"),
                entry("spells/huntress/bodachmoth", "twister web"),
                entry("spells/fireball/demonic", "impact"),
            ]),
            ..GuiApp::default()
        };

        app.mtx_search = "twister".to_string();
        app.refresh_mtx_filter();
        assert_eq!(app.mtx_filter_rows, [0, 1]);

        app.mtx_search = "fire".to_string();
        app.refresh_mtx_filter();
        assert_eq!(app.mtx_filter_rows, [2, 0]);

        app.mtx_search = "huntress twister".to_string();
        app.refresh_mtx_filter();
        assert_eq!(app.mtx_filter_rows, [1]);

        app.mtx_search = "twister !fire".to_string();
        app.refresh_mtx_filter();
        assert_eq!(app.mtx_filter_rows, [1]);
    }

    #[test]
    fn mtx_bulk_actions_only_touch_filtered_rows() {
        let mut app = mtx_app(&["spells/a", "spells/b", "pets/c"]);
        app.mtx_search = "spells".to_string();

        app.set_filtered_mtx_kept(true);
        assert_eq!(app.prefs().kept_mtx, ["spells/a", "spells/b"]);

        app.mtx_search = "spells/a".to_string();
        app.set_filtered_mtx_kept(false);
        assert_eq!(app.prefs().kept_mtx, ["spells/b"]);
    }

    #[test]
    fn apply_status_replaces_the_mtx_list_and_keeps_saved_rows() {
        let mut app = mtx_app(&["spells/old"]);
        app.kept_mtx.insert("spells/old".to_string());
        app.refresh_mtx_filter();
        let mut status = patched_status(PathBuf::from("install"));
        status.mtx_catalog = vec![MtxCatalogEntry {
            folder: "spells/new".to_string(),
            display: "New".to_string(),
            context: "Spells".to_string(),
            file_words: String::new(),
        }];

        app.apply_status(status);
        app.refresh_mtx_filter();

        assert_eq!(app.mtx_catalog[0].folder, "spells/new");
        assert_eq!(app.mtx_filter_rows, [0]);
        assert_eq!(app.prefs().kept_mtx, ["spells/old"]);
    }

    #[test]
    fn patch_request_embeds_overrides() {
        let mut app = GuiApp {
            selected_patches: HashSet::from([PatchId::Effects]),
            ..GuiApp::default()
        };
        // All-Full is left to the apply-side check. The override is embedded verbatim.
        app.effect_overrides
            .insert("fireball".to_string(), EffectLevel::Full);
        let request = app.patch_request().unwrap();
        assert_eq!(
            request.params.effect_skills,
            vec![EffectSkillOverride {
                folder: "fireball".to_string(),
                level: EffectLevel::Full,
            }]
        );

        app.effect_overrides.clear();
        let request = app.patch_request().unwrap();
        assert!(request.params.effect_skills.is_empty());
    }

    fn monster_row(display: &str, keys: &[&str]) -> MonsterCatalogRow {
        let monster_keys: Vec<String> = keys.iter().map(ToString::to_string).collect();
        MonsterCatalogRow {
            hover: Default::default(),
            display_lower: display.to_lowercase(),
            search_lower: format!("{} {}", display.to_lowercase(), monster_keys.join(" ")),
            display: display.to_string(),
            monster_keys,
            context: None,
            named: true,
        }
    }

    fn unnamed_monster_row(display: &str, keys: &[&str]) -> MonsterCatalogRow {
        MonsterCatalogRow {
            named: false,
            ..monster_row(display, keys)
        }
    }

    #[test]
    fn prefs_round_trip_monster_overrides_and_drop_reduced_entries() {
        let mother = "metadata/monsters/anchorite/anchoritemother/anchoritemother";
        let app = GuiApp::from_prefs(GuiPrefs {
            game_dir_input: String::new(),
            selected_patches: vec!["fog".to_string()],
            zoom: 2.4,
            color_mods: Vec::new(),
            effect_skills: Vec::new(),
            monster_effects: vec![
                MonsterEffectOverride {
                    monster: "metadata/monsters/boghulk/boghulk".to_string(),
                    level: EffectLevel::Reduced,
                },
                MonsterEffectOverride {
                    // Mixed case in old prefs still keys correctly.
                    monster: mother.to_uppercase(),
                    level: EffectLevel::Full,
                },
            ],
            ..GuiPrefs::default()
        });

        assert_eq!(app.monster_overrides.get(mother), Some(&EffectLevel::Full));
        assert!(
            !app.monster_overrides
                .contains_key("metadata/monsters/boghulk/boghulk")
        );

        assert_eq!(
            app.prefs().monster_effects,
            vec![MonsterEffectOverride {
                monster: mother.to_string(),
                level: EffectLevel::Full,
            }]
        );
    }

    #[test]
    fn patch_request_embeds_monster_overrides() {
        let mut app = GuiApp {
            selected_patches: HashSet::from([PatchId::Effects]),
            ..GuiApp::default()
        };
        app.monster_overrides.insert(
            "metadata/monsters/boghulk/boghulk".to_string(),
            EffectLevel::Full,
        );

        let request = app.patch_request().unwrap();

        assert_eq!(
            request.params.monster_effects,
            vec![MonsterEffectOverride {
                monster: "metadata/monsters/boghulk/boghulk".to_string(),
                level: EffectLevel::Full,
            }]
        );
    }

    #[test]
    fn monsters_filter_matches_display_and_key_text() {
        let mut app = GuiApp {
            monster_catalog: Some(vec![
                monster_row(
                    "Filthy First-born",
                    &["metadata/monsters/anchorite/anchoritemother/anchoritemother"],
                ),
                monster_row("Bog Hulk", &["metadata/monsters/boghulk/boghulk"]),
            ]),
            ..GuiApp::default()
        };

        app.monsters_search = "anchoritemother".to_string();
        app.refresh_monsters_filter();
        assert_eq!(app.monsters_filter_rows, vec![0]);

        app.monsters_search.clear();
        app.refresh_monsters_filter();
        assert_eq!(app.monsters_filter_rows, vec![0, 1]);
    }

    #[test]
    fn monster_bulk_level_applies_to_filtered_rows_only() {
        let mother = "metadata/monsters/anchorite/anchoritemother/anchoritemother";
        let runemarked =
            "metadata/monsters/anchorite/anchoritemother/runemarked/anchoritemotherrunemarked";
        let mut app = GuiApp {
            monster_catalog: Some(vec![
                monster_row("Filthy First-born", &[mother, runemarked]),
                monster_row("Bog Hulk", &["metadata/monsters/boghulk/boghulk"]),
            ]),
            ..GuiApp::default()
        };

        app.monsters_search = "first-born".to_string();
        app.apply_monster_level_to_filtered_rows(EffectLevel::Full);
        assert_eq!(app.monster_overrides.get(mother), Some(&EffectLevel::Full));
        assert_eq!(
            app.monster_overrides.get(runemarked),
            Some(&EffectLevel::Full)
        );
        assert!(
            !app.monster_overrides
                .contains_key("metadata/monsters/boghulk/boghulk")
        );

        app.apply_monster_level_to_filtered_rows(EffectLevel::Reduced);
        assert!(app.monster_overrides.is_empty());
    }

    #[test]
    fn kept_original_monster_count_groups_rows_and_keeps_stale_keys() {
        let mother = "metadata/monsters/anchorite/anchoritemother/anchoritemother";
        let runemarked =
            "metadata/monsters/anchorite/anchoritemother/runemarked/anchoritemotherrunemarked";
        let mut app = GuiApp::default();
        app.monster_overrides
            .insert(mother.to_string(), EffectLevel::Full);
        app.monster_overrides
            .insert(runemarked.to_string(), EffectLevel::Full);
        // Without a catalog every overridden key counts once.
        assert_eq!(app.kept_original_monster_count(), 2);

        // With the catalog the variants collapse into one row. A stale key still counts.
        app.monster_catalog = Some(vec![monster_row(
            "Filthy First-born",
            &[mother, runemarked],
        )]);
        assert_eq!(app.kept_original_monster_count(), 1);
        app.monster_overrides.insert(
            "metadata/monsters/removed/removed".to_string(),
            EffectLevel::Full,
        );
        assert_eq!(app.kept_original_monster_count(), 2);

        // A mixed row (only one variant still Full) stays counted.
        app.monster_overrides.remove(runemarked);
        assert_eq!(app.kept_original_monster_count(), 2);
    }

    #[test]
    fn monster_catalog_invalidates_only_when_game_dir_changes() {
        let mut app = GuiApp {
            monster_catalog: Some(vec![monster_row(
                "Bog Hulk",
                &["metadata/monsters/boghulk/boghulk"],
            )]),
            monster_catalog_dir: Some(PathBuf::from("/install/A")),
            monsters_filter_key: Some(("q".to_string(), 1, false)),
            monsters_filter_rows: vec![0],
            ..GuiApp::default()
        };
        app.monster_overrides.insert(
            "metadata/monsters/boghulk/boghulk".to_string(),
            EffectLevel::Full,
        );

        app.invalidate_monster_catalog_if_stale(Some(Path::new("/install/A")));
        assert!(app.monster_catalog.is_some());
        assert_eq!(app.monsters_filter_rows, vec![0]);

        app.invalidate_monster_catalog_if_stale(Some(Path::new("/install/B")));
        assert!(app.monster_catalog.is_none());
        assert!(app.monster_catalog_task.is_none());
        assert!(app.monster_catalog_error.is_none());
        assert!(app.monsters_filter_key.is_none());
        assert!(app.monsters_filter_rows.is_empty());
        assert_eq!(
            app.monster_overrides
                .get("metadata/monsters/boghulk/boghulk"),
            Some(&EffectLevel::Full)
        );
    }

    #[test]
    fn monster_catalog_rows_carry_search_text_and_variant_keys() {
        let rows = monster_effect_catalog_rows(vec![MonsterEffectCatalogEntry {
            display: "Filthy First-born".to_string(),
            monster_keys: vec![
                "metadata/monsters/anchorite/anchoritemother/anchoritemother".to_string(),
            ],
            family: "anchorite".to_string(),
            search_aliases: vec!["shroomlady".to_string()],
            derived_context: Vec::new(),
            named: true,
        }]);

        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].display, "Filthy First-born");
        assert_eq!(rows[0].display_lower, "filthy first-born");
        assert!(rows[0].search_lower.contains("anchorite"));
        assert!(rows[0].search_lower.contains("anchoritemother"));
        // Hand-verified aliases are searchable but never shown as the name.
        assert!(rows[0].search_lower.contains("shroomlady"));
        assert!(!rows[0].display.contains("shroomlady"));
    }

    fn catalog_entry(
        display: &str,
        family: &str,
        key: &str,
        named: bool,
        aliases: &[&str],
        context: &[&str],
    ) -> MonsterEffectCatalogEntry {
        MonsterEffectCatalogEntry {
            display: display.to_string(),
            monster_keys: vec![key.to_string()],
            family: family.to_string(),
            search_aliases: aliases.iter().map(ToString::to_string).collect(),
            derived_context: context.iter().map(ToString::to_string).collect(),
            named,
        }
    }

    #[test]
    fn monsters_filter_scopes_exact_and_poe_style_search_to_local_context() {
        let alpha = "metadata/monsters/family/alpha/alpha";
        let beta = "metadata/monsters/family/beta/beta";
        let helper = "metadata/monsters/family/beta/helper";
        let mut app = GuiApp {
            monster_catalog: Some(monster_effect_catalog_rows(vec![
                catalog_entry("Alpha Monster", "family", alpha, true, &[], &[]),
                catalog_entry("Beta Monster", "family", beta, true, &[], &[]),
                catalog_entry("helper", "family", helper, false, &[], &["Beta Monster"]),
            ])),
            ..GuiApp::default()
        };

        app.monsters_search = "beta monster".to_string();
        app.refresh_monsters_filter();
        assert_eq!(app.monsters_filter_rows, vec![1]);

        app.show_unnamed_monsters = true;
        app.refresh_monsters_filter();
        assert_eq!(app.monsters_filter_rows, vec![1, 2]);

        app.monsters_search = "\"Beta Monster\"".to_string();
        app.refresh_monsters_filter();
        assert_eq!(app.monsters_filter_rows, vec![1, 2]);

        app.monsters_search = "\"Alpha Monster\"".to_string();
        app.refresh_monsters_filter();
        assert_eq!(app.monsters_filter_rows, vec![0]);
        assert!(
            !app.monster_catalog.as_ref().unwrap()[2]
                .search_lower
                .contains("alpha monster")
        );
    }

    #[test]
    fn monster_bulk_actions_do_not_touch_sibling_context_helpers() {
        let alpha = "metadata/monsters/family/alpha/alpha";
        let beta = "metadata/monsters/family/beta/beta";
        let helper = "metadata/monsters/family/beta/helper";
        let mut app = GuiApp {
            monster_catalog: Some(monster_effect_catalog_rows(vec![
                catalog_entry("Alpha Monster", "family", alpha, true, &[], &[]),
                catalog_entry("Beta Monster", "family", beta, true, &[], &[]),
                catalog_entry("helper", "family", helper, false, &[], &["Beta Monster"]),
            ])),
            monsters_search: "\"Alpha Monster\"".to_string(),
            show_unnamed_monsters: true,
            ..GuiApp::default()
        };

        app.refresh_monsters_filter();
        let filtered_keys: Vec<&str> = app
            .monsters_filter_rows
            .iter()
            .flat_map(|&idx| {
                app.monster_catalog.as_ref().unwrap()[idx]
                    .monster_keys
                    .iter()
            })
            .map(String::as_str)
            .collect();
        assert_eq!(filtered_keys, vec![alpha]);

        app.monster_overrides
            .insert(helper.to_string(), EffectLevel::Full);
        app.apply_monster_level_to_filtered_rows(EffectLevel::Reduced);
        assert_eq!(app.monster_overrides.get(helper), Some(&EffectLevel::Full));

        app.monster_overrides.remove(helper);
        app.apply_monster_level_to_filtered_rows(EffectLevel::Full);
        assert!(!app.monster_overrides.contains_key(helper));
        assert_eq!(app.monster_overrides.get(alpha), Some(&EffectLevel::Full));
    }

    #[test]
    fn monsters_filter_hides_unnamed_rows_until_toggled() {
        let mut app = GuiApp {
            monster_catalog: Some(vec![
                monster_row("Bog Hulk", &["metadata/monsters/boghulk/boghulk"]),
                unnamed_monster_row(
                    "baronphase 2 wolf",
                    &["metadata/monsters/baron/phase2/baronphase2wolf"],
                ),
            ]),
            ..GuiApp::default()
        };

        app.refresh_monsters_filter();
        assert_eq!(app.monsters_filter_rows, vec![0]);
        assert_eq!(app.unnamed_monster_row_count(), 1);

        app.show_unnamed_monsters = true;
        app.refresh_monsters_filter();
        assert_eq!(app.monsters_filter_rows, vec![0, 1]);
    }

    #[test]
    fn monster_bulk_level_skips_hidden_unnamed_rows_and_hint_counts_them() {
        let hulk = "metadata/monsters/boghulk/boghulk";
        let wolf = "metadata/monsters/baron/phase2/baronphase2wolf";
        let mut app = GuiApp {
            monster_catalog: Some(vec![
                monster_row("Bog Hulk", &[hulk]),
                unnamed_monster_row("baronphase 2 wolf", &[wolf]),
            ]),
            ..GuiApp::default()
        };
        // Old-config style override on a row that is hidden by default.
        app.monster_overrides
            .insert(wolf.to_string(), EffectLevel::Full);

        app.refresh_monsters_filter();
        assert_eq!(app.monsters_filter_rows, vec![0]);
        assert_eq!(app.overridden_unnamed_monster_row_count(), 1);

        // "Reduce shown" with unnamed rows hidden only touches visible rows.
        app.apply_monster_level_to_filtered_rows(EffectLevel::Reduced);
        assert_eq!(app.monster_overrides.get(wolf), Some(&EffectLevel::Full));

        // "Keep shown" likewise only reaches the visible named row.
        app.apply_monster_level_to_filtered_rows(EffectLevel::Full);
        assert_eq!(app.monster_overrides.get(hulk), Some(&EffectLevel::Full));

        // With the checkbox on the bulk buttons reach everything again.
        app.show_unnamed_monsters = true;
        app.apply_monster_level_to_filtered_rows(EffectLevel::Reduced);
        assert!(app.monster_overrides.is_empty());
        assert_eq!(app.overridden_unnamed_monster_row_count(), 0);
    }

    #[test]
    fn monster_catalog_rows_attach_context_suffix_to_fallback_rows_only() {
        assert_eq!(
            monster_context_suffix(&[
                "Count Geonor".to_string(),
                "Geonor, the Putrid Wolf".to_string(),
                "Geonor Guard".to_string(),
            ]),
            Some("Count Geonor / Geonor, the Putrid Wolf …".to_string())
        );
        assert_eq!(monster_context_suffix(&[]), None);

        let rows = monster_effect_catalog_rows(vec![
            catalog_entry(
                "Count Geonor",
                "baron",
                "metadata/monsters/baron/a",
                true,
                &[],
                &[],
            ),
            catalog_entry(
                "Geonor, the Putrid Wolf",
                "baron",
                "metadata/monsters/baron/b",
                true,
                &[],
                &[],
            ),
            catalog_entry(
                "Geonor Guard",
                "baron",
                "metadata/monsters/baron/c",
                true,
                &[],
                &[],
            ),
            catalog_entry(
                "baronphase 2 wolf",
                "baron",
                "metadata/monsters/baron/phase2/wolf",
                false,
                &[],
                &["Count Geonor", "Geonor, the Putrid Wolf", "Geonor Guard"],
            ),
            catalog_entry(
                "atziriphase 1",
                "atziri",
                "metadata/monsters/atziri/p1",
                false,
                &[],
                &["atziri"],
            ),
        ]);

        // Named rows have no suffix. Fallback rows show at most two context names.
        assert!(rows.iter().take(3).all(|row| row.context.is_none()));
        assert_eq!(
            rows[3].context.as_deref(),
            Some("Count Geonor / Geonor, the Putrid Wolf …")
        );
        assert_eq!(rows[4].context.as_deref(), Some("atziri"));
    }

    #[test]
    fn monster_catalog_rows_suffix_family_on_duplicate_display_names() {
        let entry = |display: &str, family: &str, key: &str| MonsterEffectCatalogEntry {
            display: display.to_string(),
            monster_keys: vec![key.to_string()],
            family: family.to_string(),
            search_aliases: Vec::new(),
            derived_context: Vec::new(),
            named: true,
        };
        let rows = monster_effect_catalog_rows(vec![
            entry("Daemon", "daemon", "metadata/monsters/daemon/daemon"),
            entry(
                "Daemon",
                "leaguedelirium",
                "metadata/monsters/leaguedelirium/deliriumskilldaemoncold",
            ),
            entry("Bog Hulk", "boghulk", "metadata/monsters/boghulk/boghulk"),
        ]);

        assert_eq!(rows[0].display, "Daemon (daemon)");
        assert_eq!(rows[1].display, "Daemon (leaguedelirium)");
        assert_eq!(rows[2].display, "Bog Hulk");
        // The filter still keys off the raw display text.
        assert!(rows.iter().take(2).all(|row| row.display_lower == "daemon"));
    }

    #[test]
    fn effects_filter_matches_folder_and_display_text() {
        let mut app = GuiApp {
            effect_catalog: Some(
                [
                    ("cold_herald_of_ice", "Herald of Ice"),
                    ("fireball", "Fireball"),
                ]
                .into_iter()
                .map(|(folder, display)| {
                    let display = display.to_string();
                    EffectFolderRow {
                        hover: Default::default(),
                        folders: vec![folder.to_string()],
                        display_lower: display.to_lowercase(),
                        display,
                        search_lower: folder.to_string(),
                    }
                })
                .collect(),
            ),
            ..GuiApp::default()
        };

        app.effects_search = "herald ice".to_string();
        app.refresh_effects_filter();
        assert_eq!(app.effects_filter_rows, vec![0]);

        app.effects_search.clear();
        app.refresh_effects_filter();
        assert_eq!(app.effects_filter_rows, vec![0, 1]);
    }

    #[test]
    fn effect_catalog_invalidates_only_when_game_dir_changes() {
        let mut app = GuiApp {
            effect_catalog: Some(vec![EffectFolderRow {
                hover: Default::default(),
                folders: vec!["fireball".to_string()],
                display: "Fireball".to_string(),
                display_lower: "fireball".to_string(),
                search_lower: "fireball greaterfireball".to_string(),
            }]),
            effect_catalog_dir: Some(PathBuf::from("/install/A")),
            effects_filter_key: Some(("q".to_string(), 1)),
            effects_filter_rows: vec![0],
            ..GuiApp::default()
        };
        app.effect_overrides
            .insert("fireball".to_string(), EffectLevel::Full);

        app.invalidate_effect_catalog_if_stale(Some(Path::new("/install/A")));
        assert!(app.effect_catalog.is_some());
        assert!(app.effects_filter_key.is_some());
        assert_eq!(app.effects_filter_rows, vec![0]);

        app.invalidate_effect_catalog_if_stale(Some(Path::new("/install/B")));
        assert!(app.effect_catalog.is_none());
        assert!(app.effect_catalog_task.is_none());
        assert!(app.effect_catalog_error.is_none());
        assert!(app.effects_filter_key.is_none());
        assert!(app.effects_filter_rows.is_empty());
        assert_eq!(
            app.effect_overrides.get("fireball"),
            Some(&EffectLevel::Full)
        );
    }

    #[test]
    fn effect_bulk_level_applies_to_filtered_rows_only() {
        let mut app = GuiApp {
            effect_catalog: Some(vec![
                EffectFolderRow {
                    hover: Default::default(),
                    folders: vec!["fire_heraldofash".to_string(), "herald_of_fire".to_string()],
                    display: "Herald of Ash".to_string(),
                    display_lower: "herald of ash".to_string(),
                    search_lower:
                        "herald of ash herald_of_ash heraldofash fire_heraldofash herald_of_fire"
                            .to_string(),
                },
                EffectFolderRow {
                    hover: Default::default(),
                    folders: vec!["fireball".to_string()],
                    display: "Fireball".to_string(),
                    display_lower: "fireball".to_string(),
                    search_lower: "fireball greaterfireball".to_string(),
                },
            ]),
            ..GuiApp::default()
        };

        app.effects_search = "herald".to_string();
        app.apply_effect_level_to_filtered_rows(EffectLevel::Full);
        assert_eq!(
            app.effect_overrides.get("fire_heraldofash"),
            Some(&EffectLevel::Full)
        );
        assert_eq!(
            app.effect_overrides.get("herald_of_fire"),
            Some(&EffectLevel::Full)
        );
        assert!(!app.effect_overrides.contains_key("fireball"));

        app.apply_effect_level_to_filtered_rows(EffectLevel::Reduced);
        assert!(app.effect_overrides.is_empty());
    }

    #[test]
    fn kept_original_count_uses_skill_rows_when_catalog_is_loaded() {
        let mut app = GuiApp {
            effect_catalog: Some(vec![
                EffectFolderRow {
                    hover: Default::default(),
                    folders: vec!["lightning_herald".to_string(), "herald_of_thunder".to_string()],
                    display: "Herald of Thunder".to_string(),
                    display_lower: "herald of thunder".to_string(),
                    search_lower: "herald of thunder herald_of_thunder heraldofthunder lightning_herald herald_of_thunder".to_string(),
                },
                EffectFolderRow {
                    hover: Default::default(),
                    folders: vec!["fireball".to_string()],
                    display: "Fireball".to_string(),
                    display_lower: "fireball".to_string(),
                    search_lower: "fireball greaterfireball".to_string(),
                },
            ]),
            ..GuiApp::default()
        };
        app.effect_overrides
            .insert("lightning_herald".to_string(), EffectLevel::Full);
        app.effect_overrides
            .insert("herald_of_thunder".to_string(), EffectLevel::Full);
        assert_eq!(app.kept_original_effect_skill_count(), 1);

        app.effect_overrides
            .insert("fireball".to_string(), EffectLevel::Full);
        assert_eq!(app.kept_original_effect_skill_count(), 2);

        // A mixed row still renders some original visuals, so it stays counted.
        app.effect_overrides.remove("herald_of_thunder");
        assert_eq!(app.kept_original_effect_skill_count(), 2);
    }

    #[test]
    fn kept_original_count_falls_back_to_folders_without_catalog_rows() {
        let mut app = GuiApp::default();
        app.effect_overrides
            .insert("lightning_herald".to_string(), EffectLevel::Full);
        app.effect_overrides
            .insert("herald_of_thunder".to_string(), EffectLevel::Full);
        assert_eq!(app.kept_original_effect_skill_count(), 2);
        app.effect_catalog = Some(Vec::new());
        assert_eq!(app.kept_original_effect_skill_count(), 2);
    }

    #[test]
    fn kept_original_count_preserves_folder_fallbacks() {
        let mut app = GuiApp::default();
        app.effect_overrides
            .insert("lightning_herald".to_string(), EffectLevel::Full);
        app.effect_overrides
            .insert("herald_of_thunder".to_string(), EffectLevel::Full);
        assert_eq!(app.kept_original_effect_skill_count(), 2);

        app.effect_catalog = Some(vec![EffectFolderRow {
            hover: Default::default(),
            folders: vec!["fireball".to_string()],
            display: "Fireball".to_string(),
            display_lower: "fireball".to_string(),
            search_lower: "fireball greaterfireball".to_string(),
        }]);
        app.effect_overrides
            .insert("fireball".to_string(), EffectLevel::Full);
        assert_eq!(app.kept_original_effect_skill_count(), 3);
    }

    #[test]
    fn effect_catalog_rows_keep_skill_first_grouping() {
        let rows = effect_skill_catalog_rows(vec![
            EffectSkillCatalogEntry {
                active_skill_id: "herald_of_ash".to_string(),
                display: "Herald of Ash".to_string(),
                action_type: "HeraldOfAsh".to_string(),
                folders: vec!["fire_heraldofash".to_string(), "herald_of_fire".to_string()],
            },
            EffectSkillCatalogEntry {
                active_skill_id: "fireball".to_string(),
                display: "Fireball".to_string(),
                action_type: "GreaterFireball".to_string(),
                folders: vec!["fireball".to_string()],
            },
        ]);

        assert_eq!(rows.len(), 2);
        let herald = rows
            .iter()
            .find(|row| row.display == "Herald of Ash")
            .unwrap();
        assert_eq!(
            herald.folders,
            vec!["fire_heraldofash".to_string(), "herald_of_fire".to_string()]
        );
        assert_eq!(
            herald.hover.text(),
            "herald_of_ash\nHeraldOfAsh\nfire_heraldofash\nherald_of_fire"
        );
        assert!(herald.search_lower.contains("herald_of_ash"));
        assert!(herald.search_lower.contains("heraldofash"));
        assert!(herald.search_lower.contains("fire_heraldofash"));
        assert!(herald.search_lower.contains("herald_of_fire"));
    }

    fn other_catalog_entries() -> Vec<OtherEffectCatalogEntry> {
        vec![
            OtherEffectCatalogEntry {
                folder: "ground_effects/fire".to_string(),
                display: "Ground Fire".to_string(),
            },
            OtherEffectCatalogEntry {
                folder: "ground_effects/cold".to_string(),
                display: "Ground Cold".to_string(),
            },
            OtherEffectCatalogEntry {
                folder: "ambient_sparkles.ao".to_string(),
                display: "Ambient Sparkles".to_string(),
            },
        ]
    }

    #[test]
    fn other_effect_catalog_rows_lowercase_folders_and_index_search_text() {
        let rows = other_effect_catalog_rows(other_catalog_entries());

        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].folder, "ground_effects/fire");
        assert_eq!(rows[0].display, "Ground Fire");
        assert_eq!(rows[0].display_lower, "ground fire");
        assert!(rows[0].search_lower.contains("ground fire"));
        assert!(rows[0].search_lower.contains("ground_effects/fire"));
        assert_eq!(rows[2].folder, "ambient_sparkles.ao");
    }

    #[test]
    fn other_effect_level_reports_inherited_legacy_full_parents() {
        let mut app = GuiApp {
            other_catalog: Some(other_effect_catalog_rows(other_catalog_entries())),
            ..GuiApp::default()
        };
        assert_eq!(
            app.other_effect_level("ground_effects/fire"),
            EffectLevel::Reduced
        );

        app.effect_overrides
            .insert("ground_effects".to_string(), EffectLevel::Full);
        assert_eq!(
            app.other_effect_level("ground_effects/fire"),
            EffectLevel::Full
        );
        assert_eq!(
            app.other_effect_level("ground_effects/cold"),
            EffectLevel::Full
        );
        assert_eq!(
            app.other_effect_level("ambient_sparkles.ao"),
            EffectLevel::Reduced
        );
    }

    #[test]
    fn other_toggle_to_reduced_expands_legacy_parent_preserving_siblings() {
        let mut app = GuiApp {
            other_catalog: Some(other_effect_catalog_rows(other_catalog_entries())),
            ..GuiApp::default()
        };
        app.effect_overrides
            .insert("ground_effects".to_string(), EffectLevel::Full);

        app.set_other_effect_level("ground_effects/fire", EffectLevel::Reduced);

        assert!(!app.effect_overrides.contains_key("ground_effects"));
        assert!(!app.effect_overrides.contains_key("ground_effects/fire"));
        assert_eq!(
            app.effect_overrides.get("ground_effects/cold"),
            Some(&EffectLevel::Full)
        );
        assert_eq!(
            app.other_effect_level("ground_effects/fire"),
            EffectLevel::Reduced
        );
        assert_eq!(
            app.other_effect_level("ground_effects/cold"),
            EffectLevel::Full
        );
        assert!(!app.effect_overrides.contains_key("ambient_sparkles.ao"));
    }

    #[test]
    fn other_toggle_without_catalog_never_loses_legacy_parent() {
        let mut app = GuiApp::default();
        app.effect_overrides
            .insert("ground_effects".to_string(), EffectLevel::Full);

        // Without a catalog the broad parent cannot be expanded, so it stays.
        app.set_other_effect_level("ground_effects/fire", EffectLevel::Reduced);

        assert_eq!(
            app.effect_overrides.get("ground_effects"),
            Some(&EffectLevel::Full)
        );
    }

    #[test]
    fn other_bulk_level_applies_to_filtered_rows_only_and_keeps_skills() {
        let mut app = GuiApp {
            other_catalog: Some(other_effect_catalog_rows(other_catalog_entries())),
            effect_catalog: Some(vec![EffectFolderRow {
                hover: Default::default(),
                folders: vec!["fireball".to_string()],
                display: "Fireball".to_string(),
                display_lower: "fireball".to_string(),
                search_lower: "fireball greaterfireball".to_string(),
            }]),
            ..GuiApp::default()
        };
        app.effect_overrides
            .insert("fireball".to_string(), EffectLevel::Full);

        app.others_search = "ground fire".to_string();
        app.apply_other_effect_level_to_filtered_rows(EffectLevel::Full);
        assert_eq!(
            app.effect_overrides.get("ground_effects/fire"),
            Some(&EffectLevel::Full)
        );
        assert!(!app.effect_overrides.contains_key("ground_effects/cold"));
        assert_eq!(
            app.effect_overrides.get("fireball"),
            Some(&EffectLevel::Full)
        );

        app.apply_other_effect_level_to_filtered_rows(EffectLevel::Reduced);
        assert!(!app.effect_overrides.contains_key("ground_effects/fire"));
        assert_eq!(
            app.effect_overrides.get("fireball"),
            Some(&EffectLevel::Full)
        );

        app.effects_search = "fireball".to_string();
        app.apply_effect_level_to_filtered_rows(EffectLevel::Reduced);
        assert!(!app.effect_overrides.contains_key("fireball"));
        assert!(!app.effect_overrides.contains_key("ground_effects/fire"));
    }

    #[test]
    fn other_bulk_reduced_under_legacy_parent_preserves_off_filter_siblings() {
        let mut app = GuiApp {
            other_catalog: Some(other_effect_catalog_rows(other_catalog_entries())),
            ..GuiApp::default()
        };
        app.effect_overrides
            .insert("ground_effects".to_string(), EffectLevel::Full);

        app.others_search = "ground fire".to_string();
        app.apply_other_effect_level_to_filtered_rows(EffectLevel::Reduced);

        assert!(!app.effect_overrides.contains_key("ground_effects"));
        assert!(!app.effect_overrides.contains_key("ground_effects/fire"));
        assert_eq!(
            app.effect_overrides.get("ground_effects/cold"),
            Some(&EffectLevel::Full)
        );
    }

    #[test]
    fn others_filter_matches_display_and_folder_text() {
        let mut app = GuiApp {
            other_catalog: Some(other_effect_catalog_rows(other_catalog_entries())),
            ..GuiApp::default()
        };

        app.others_search = "ground fire".to_string();
        app.refresh_others_filter();
        assert_eq!(app.others_filter_rows, vec![0]);

        app.others_search = "ambient_sparkles".to_string();
        app.refresh_others_filter();
        assert_eq!(app.others_filter_rows, vec![2]);

        app.others_search.clear();
        app.refresh_others_filter();
        assert_eq!(app.others_filter_rows, vec![0, 1, 2]);
    }

    #[test]
    fn skill_count_excludes_others_folders_once_others_catalog_loads() {
        let mut app = GuiApp::default();
        app.effect_overrides
            .insert("fireball".to_string(), EffectLevel::Full);
        app.effect_overrides
            .insert("ground_effects/fire".to_string(), EffectLevel::Full);
        app.effect_overrides
            .insert("ground_effects".to_string(), EffectLevel::Full);

        app.effect_catalog = Some(vec![EffectFolderRow {
            hover: Default::default(),
            folders: vec!["fireball".to_string()],
            display: "Fireball".to_string(),
            display_lower: "fireball".to_string(),
            search_lower: "fireball greaterfireball".to_string(),
        }]);
        assert_eq!(app.kept_original_effect_skill_count(), 3);
        assert_eq!(app.kept_original_other_effect_count(), 0);

        // Once loaded, Others folders and their broad parent move counts.
        app.other_catalog = Some(other_effect_catalog_rows(other_catalog_entries()));
        assert_eq!(app.kept_original_effect_skill_count(), 1);
        assert_eq!(app.kept_original_other_effect_count(), 2);

        app.set_other_effect_level("ground_effects/fire", EffectLevel::Reduced);
        assert_eq!(app.kept_original_other_effect_count(), 1);
        assert_eq!(app.kept_original_effect_skill_count(), 1);
    }

    fn supports_skill_row() -> EffectFolderRow {
        EffectFolderRow {
            hover: Default::default(),
            folders: vec!["supports/runicsupports/bitterdead".to_string()],
            display: "Bitterdead".to_string(),
            display_lower: "bitterdead".to_string(),
            search_lower: "bitterdead supports/runicsupports/bitterdead".to_string(),
        }
    }

    fn supports_other_entries() -> Vec<OtherEffectCatalogEntry> {
        vec![
            OtherEffectCatalogEntry {
                folder: "supports/runicsupports/unknown".to_string(),
                display: "Unknown".to_string(),
            },
            OtherEffectCatalogEntry {
                folder: "supports/sibling".to_string(),
                display: "Sibling".to_string(),
            },
        ]
    }

    fn supports_app() -> GuiApp {
        GuiApp {
            effect_catalog: Some(vec![supports_skill_row()]),
            other_catalog: Some(other_effect_catalog_rows(supports_other_entries())),
            ..GuiApp::default()
        }
    }

    #[test]
    fn supports_parent_reducing_others_preserves_skill_sibling() {
        let mut app = supports_app();
        app.effect_overrides
            .insert("supports".to_string(), EffectLevel::Full);

        assert_eq!(
            app.other_effect_level("supports/runicsupports/unknown"),
            EffectLevel::Full
        );
        assert_eq!(
            app.effect_level_for_folders(&["supports/runicsupports/bitterdead".to_string()]),
            Some(EffectLevel::Full)
        );
        assert_eq!(app.kept_original_effect_skill_count(), 1);
        assert_eq!(app.kept_original_other_effect_count(), 2);

        assert!(app.set_other_effect_level("supports/runicsupports/unknown", EffectLevel::Reduced));

        assert!(!app.effect_overrides.contains_key("supports"));
        assert!(
            !app.effect_overrides
                .contains_key("supports/runicsupports/unknown")
        );
        assert_eq!(
            app.effect_overrides
                .get("supports/runicsupports/bitterdead"),
            Some(&EffectLevel::Full)
        );
        assert_eq!(
            app.effect_overrides.get("supports/sibling"),
            Some(&EffectLevel::Full)
        );
        assert_eq!(
            app.other_effect_level("supports/runicsupports/unknown"),
            EffectLevel::Reduced
        );
        assert_eq!(
            app.other_effect_level("supports/sibling"),
            EffectLevel::Full
        );
        assert_eq!(
            app.effect_level_for_folders(&["supports/runicsupports/bitterdead".to_string()]),
            Some(EffectLevel::Full)
        );
        assert_eq!(app.kept_original_effect_skill_count(), 1);
        assert_eq!(app.kept_original_other_effect_count(), 1);
    }

    #[test]
    fn supports_parent_reducing_skill_preserves_others_siblings() {
        let mut app = supports_app();
        app.effect_overrides
            .insert("supports".to_string(), EffectLevel::Full);

        assert!(app.set_skill_folders_level(
            &["supports/runicsupports/bitterdead".to_string()],
            EffectLevel::Reduced
        ));

        assert!(!app.effect_overrides.contains_key("supports"));
        assert!(
            !app.effect_overrides
                .contains_key("supports/runicsupports/bitterdead")
        );
        assert_eq!(
            app.effect_overrides.get("supports/runicsupports/unknown"),
            Some(&EffectLevel::Full)
        );
        assert_eq!(
            app.effect_overrides.get("supports/sibling"),
            Some(&EffectLevel::Full)
        );
        assert_eq!(
            app.effect_level_for_folders(&["supports/runicsupports/bitterdead".to_string()]),
            Some(EffectLevel::Reduced)
        );
        assert_eq!(
            app.other_effect_level("supports/runicsupports/unknown"),
            EffectLevel::Full
        );
        assert_eq!(app.kept_original_effect_skill_count(), 0);
        assert_eq!(app.kept_original_other_effect_count(), 2);
    }

    #[test]
    fn supports_migration_without_skill_catalog_leaves_everything_intact() {
        let mut app = GuiApp {
            other_catalog: Some(other_effect_catalog_rows(supports_other_entries())),
            ..GuiApp::default()
        };
        app.effect_overrides
            .insert("supports".to_string(), EffectLevel::Full);
        app.effect_overrides
            .insert("supports/sibling".to_string(), EffectLevel::Full);
        app.effect_overrides.insert(
            "supports/runicsupports/unknown".to_string(),
            EffectLevel::Full,
        );

        // The skill sibling is unknowable without its catalog: all intact.
        assert!(
            !app.set_other_effect_level("supports/runicsupports/unknown", EffectLevel::Reduced)
        );
        assert_eq!(
            app.effect_overrides.get("supports"),
            Some(&EffectLevel::Full)
        );
        assert_eq!(
            app.effect_overrides.get("supports/sibling"),
            Some(&EffectLevel::Full)
        );
        assert_eq!(
            app.effect_overrides.get("supports/runicsupports/unknown"),
            Some(&EffectLevel::Full)
        );

        app.others_search = "unknown".to_string();
        assert!(!app.apply_other_effect_level_to_filtered_rows(EffectLevel::Reduced));
        assert_eq!(
            app.effect_overrides.get("supports"),
            Some(&EffectLevel::Full)
        );
        assert_eq!(
            app.effect_overrides.get("supports/runicsupports/unknown"),
            Some(&EffectLevel::Full)
        );

        // Exact removals without a covering parent still work while incomplete.
        let mut exact = GuiApp {
            other_catalog: Some(other_effect_catalog_rows(supports_other_entries())),
            ..GuiApp::default()
        };
        exact
            .effect_overrides
            .insert("supports/sibling".to_string(), EffectLevel::Full);
        assert!(exact.set_other_effect_level("supports/sibling", EffectLevel::Reduced));
        assert!(!exact.effect_overrides.contains_key("supports/sibling"));
    }

    #[test]
    fn ground_migration_does_not_need_skill_catalog() {
        let mut app = GuiApp {
            other_catalog: Some(other_effect_catalog_rows(other_catalog_entries())),
            ..GuiApp::default()
        };
        app.effect_overrides
            .insert("ground_effects".to_string(), EffectLevel::Full);

        assert!(app.set_other_effect_level("ground_effects/fire", EffectLevel::Reduced));
        assert!(!app.effect_overrides.contains_key("ground_effects"));
        assert_eq!(
            app.effect_overrides.get("ground_effects/cold"),
            Some(&EffectLevel::Full)
        );
    }

    #[test]
    fn skill_effect_level_and_counts_follow_inherited_parents() {
        let mut app = supports_app();
        app.effect_overrides
            .insert("supports".to_string(), EffectLevel::Full);

        assert_eq!(
            app.effect_level_for_folders(&["supports/runicsupports/bitterdead".to_string()]),
            Some(EffectLevel::Full)
        );
        assert_eq!(app.kept_original_effect_skill_count(), 1);

        app.effect_catalog = Some(vec![EffectFolderRow {
            hover: Default::default(),
            folders: vec![
                "supports/runicsupports/bitterdead".to_string(),
                "fireball".to_string(),
            ],
            display: "Mixed".to_string(),
            display_lower: "mixed".to_string(),
            search_lower: "mixed".to_string(),
        }]);
        assert_eq!(
            app.effect_level_for_folders(&[
                "supports/runicsupports/bitterdead".to_string(),
                "fireball".to_string()
            ]),
            None
        );
        assert_eq!(app.kept_original_effect_skill_count(), 1);
    }

    #[test]
    fn active_tab_loading_invalidates_stale_skill_and_other_catalogs() {
        let mut app = GuiApp {
            effect_catalog: Some(vec![supports_skill_row()]),
            effect_catalog_dir: Some(PathBuf::from("/install/A")),
            other_catalog: Some(other_effect_catalog_rows(supports_other_entries())),
            other_catalog_dir: Some(PathBuf::from("/install/A")),
            game_dir_input: "/install/B".to_string(),
            effects_editor_tab: EffectsEditorTab::Others,
            ..GuiApp::default()
        };

        app.ensure_active_effects_tab_loading();

        // Stale catalogs must not be trusted across game directories.
        assert!(app.effect_catalog.is_none());
        assert!(app.other_catalog.is_none());
        assert!(app.effect_catalog_task.is_some());
        assert!(app.other_catalog_task.is_some());
    }

    #[test]
    fn effects_editor_accessible_for_effects_or_particles_only() {
        let mut app = GuiApp::default();
        app.selected_patches.clear();
        assert!(!app.effects_editor_accessible());

        app.selected_patches.insert(PatchId::Effects);
        assert!(app.effects_editor_accessible());

        app.selected_patches.clear();
        app.selected_patches.insert(PatchId::Particles);
        assert!(app.effects_editor_accessible());

        app.selected_patches.insert(PatchId::Effects);
        assert!(app.effects_editor_accessible());
    }

    #[test]
    fn prefs_round_trip_others_folders_through_existing_effect_skills_field() {
        let app = GuiApp::from_prefs(GuiPrefs {
            game_dir_input: String::new(),
            selected_patches: vec!["fog".to_string()],
            zoom: 2.4,
            color_mods: Vec::new(),
            effect_skills: vec![
                EffectSkillOverride {
                    folder: "fireball".to_string(),
                    level: EffectLevel::Full,
                },
                EffectSkillOverride {
                    folder: "ground_effects/fire".to_string(),
                    level: EffectLevel::Full,
                },
            ],
            monster_effects: Vec::new(),
            ..GuiPrefs::default()
        });

        assert_eq!(
            app.effect_overrides.get("ground_effects/fire"),
            Some(&EffectLevel::Full)
        );
        assert_eq!(
            app.prefs().effect_skills,
            vec![
                EffectSkillOverride {
                    folder: "fireball".to_string(),
                    level: EffectLevel::Full,
                },
                EffectSkillOverride {
                    folder: "ground_effects/fire".to_string(),
                    level: EffectLevel::Full,
                },
            ]
        );
        let request = app.patch_request().unwrap();
        assert!(request.params.effect_skills.contains(&EffectSkillOverride {
            folder: "ground_effects/fire".to_string(),
            level: EffectLevel::Full,
        }));
    }

    #[test]
    fn other_catalog_invalidates_only_when_game_dir_changes() {
        let mut app = GuiApp {
            other_catalog: Some(other_effect_catalog_rows(other_catalog_entries())),
            other_catalog_dir: Some(PathBuf::from("/install/A")),
            others_filter_key: Some(("q".to_string(), 3)),
            others_filter_rows: vec![0],
            ..GuiApp::default()
        };
        app.effect_overrides
            .insert("ground_effects/fire".to_string(), EffectLevel::Full);

        app.invalidate_other_effect_catalog_if_stale(Some(Path::new("/install/A")));
        assert!(app.other_catalog.is_some());
        assert!(app.others_filter_key.is_some());
        assert_eq!(app.others_filter_rows, vec![0]);

        app.invalidate_other_effect_catalog_if_stale(Some(Path::new("/install/B")));
        assert!(app.other_catalog.is_none());
        assert!(app.other_catalog_task.is_none());
        assert!(app.other_catalog_error.is_none());
        assert!(app.others_filter_key.is_none());
        assert!(app.others_filter_rows.is_empty());
        assert_eq!(
            app.effect_overrides.get("ground_effects/fire"),
            Some(&EffectLevel::Full)
        );
    }

    fn catalog_row(stat_id: &str, text: &str) -> CatalogRow {
        let text = display_stat_text(text);
        CatalogRow {
            stat_id_lower: stat_id.to_lowercase(),
            text_lower: text.to_lowercase(),
            stat_id: stat_id.to_string(),
            text,
        }
    }

    #[test]
    fn color_filter_matches_query_words_in_any_order_against_display_text() {
        let mut app = GuiApp::from_prefs(GuiPrefs {
            game_dir_input: String::new(),
            selected_patches: Vec::new(),
            zoom: 2.4,
            color_mods: Vec::new(),
            effect_skills: Vec::new(),
            monster_effects: Vec::new(),
            ..GuiPrefs::default()
        });
        app.stat_catalog = Some(vec![
            catalog_row(
                "map_ritual_omen_chance_+%",
                "[ContainsRitual|Ritual] Favours in Map have {0}% increased chance to be [Omen|Omens]",
            ),
            catalog_row("map_monsters_life_+%", "{0}% more Monster Life"),
        ]);

        // Loose phrasing with markup-hidden words and different word forms.
        app.color_search = "increase chance to be omen".to_string();
        app.refresh_color_filter();
        assert_eq!(app.color_filter_rows.len(), 1);
        assert!(matches!(app.color_filter_rows[0], ColorRowRef::Catalog(0)));

        app.color_mods = default_color_mods();
        app.stat_catalog.as_mut().unwrap().push(catalog_row(
            "map_monsters_damage_+%",
            "{0}% more Monster Damage",
        ));
        app.stat_catalog
            .as_mut()
            .unwrap()
            .sort_by(|a, b| a.stat_id.cmp(&b.stat_id));
        app.color_search = "more damage monster".to_string();
        app.color_filter_key = None;
        app.refresh_color_filter();
        assert!(
            app.color_filter_rows
                .iter()
                .any(|row| matches!(row, ColorRowRef::Config(idx)
                if app.color_mods[*idx].stat_id == "map_monsters_damage_+%"))
        );

        // PoE2-style regex: alternation, quoted phrases, and `!` exclusion.
        app.color_search = "omen|monster".to_string();
        app.color_filter_key = None;
        app.refresh_color_filter();
        assert!(app.color_filter_rows.len() >= 3);
        app.color_search = "\"chance to be\" !monster".to_string();
        app.color_filter_key = None;
        app.refresh_color_filter();
        assert_eq!(app.color_filter_rows.len(), 1);
        assert!(matches!(app.color_filter_rows[0], ColorRowRef::Catalog(_)));

        app.color_search.clear();
        app.refresh_color_filter();
        let catalog_len = app.stat_catalog.as_ref().unwrap().len();
        let configured_in_catalog = app
            .stat_catalog
            .as_ref()
            .unwrap()
            .iter()
            .filter(|row| app.color_mods.iter().any(|e| e.stat_id == row.stat_id))
            .count();
        assert_eq!(
            app.color_filter_rows.len(),
            app.color_mods.len() + catalog_len - configured_in_catalog
        );
    }
}
