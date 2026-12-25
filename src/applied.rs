use crate::{GuiApp, mtx_folder_listed};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use tiny_poe2smoother::app::PatchState;
use tiny_poe2smoother::patches::{
    AtlasHighlight, EffectLevel, MinimapStyle, MonsterIconStyle, ObjectIconStyle, ObjectKind,
    PatchId, PatchOptions, Rarity, all_patches, patch_options,
};

/// The settings of the last Apply that worked. The game files don't say which settings made
/// them, so this is what shows that something changed since.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppliedSettings {
    patches: Vec<String>,
    options: PatchOptions,
    zoom: f64,
    minimap: MinimapStyle,
    monster_icons: MonsterIconStyle,
    object_icons: ObjectIconStyle,
    atlas: AtlasHighlight,
    mod_colors: HashMap<String, [u8; 3]>,
    effect_overrides: HashMap<String, EffectLevel>,
    monster_overrides: HashMap<String, EffectLevel>,
    kept_mtx: BTreeSet<String>,
}

impl AppliedSettings {
    pub fn of(app: &GuiApp) -> Self {
        Self {
            patches: selected_names(app).map(str::to_string).collect(),
            options: app.options.clone(),
            zoom: app.zoom,
            minimap: app.minimap,
            monster_icons: app.monster_icons,
            object_icons: app.object_icons,
            atlas: app.atlas.clone(),
            mod_colors: colored_mods(app)
                .map(|(id, color)| (id.to_string(), color))
                .collect(),
            effect_overrides: app.effect_overrides.clone(),
            monster_overrides: app.monster_overrides.clone(),
            kept_mtx: app.kept_mtx.clone(),
        }
    }

    /// Runs every repaint, so it doesn't allocate. What an Apply would ignore doesn't count,
    /// such as the icon of an unchecked object or the colors of a setting that is off.
    fn matches(&self, app: &GuiApp) -> bool {
        selected_names(app).eq(self.patches.iter().map(String::as_str))
            && app
                .selected_patches
                .iter()
                .all(|&patch| self.matches_patch(app, patch))
    }

    fn matches_patch(&self, app: &GuiApp, patch: PatchId) -> bool {
        let on = |key| app.options.enabled(patch, key);
        let same_options = patch_options(patch)
            .iter()
            .all(|option| on(option.key) == self.options.enabled(patch, option.key));
        same_options
            && match patch {
                // The patch writes one decimal.
                PatchId::Camera => (self.zoom - app.zoom).abs() < 0.05,
                PatchId::Minimap => self.minimap == app.minimap,
                PatchId::MonsterIcons => Rarity::ALL
                    .into_iter()
                    .filter(|rarity| on(rarity.key()))
                    .all(|rarity| self.monster_icons.get(rarity) == app.monster_icons.get(rarity)),
                PatchId::ObjectIcons => ObjectKind::ALL
                    .into_iter()
                    .filter(|kind| on(kind.key()))
                    .all(|kind| self.object_icons.get(kind) == app.object_icons.get(kind)),
                PatchId::AtlasNodes => self.atlas == app.atlas,
                PatchId::ColorMods => {
                    colored_mods(app).count() == self.mod_colors.len()
                        && colored_mods(app)
                            .all(|(id, color)| self.mod_colors.get(id) == Some(&color))
                }
                PatchId::Effects => {
                    self.effect_overrides == app.effect_overrides
                        && self.monster_overrides == app.monster_overrides
                }
                PatchId::MtxSoft => {
                    let portals = on("town_portals");
                    let listed = |folder: &&String| mtx_folder_listed(folder, portals);
                    self.kept_mtx
                        .iter()
                        .filter(listed)
                        .eq(app.kept_mtx.iter().filter(listed))
                }
                _ => true,
            }
    }
}

pub fn has_unapplied_changes(app: &GuiApp) -> bool {
    app.status
        .as_ref()
        .is_some_and(|status| status.patch_state == PatchState::Patched)
        && app
            .applied
            .as_ref()
            .is_some_and(|applied| !applied.matches(app))
}

fn selected_names(app: &GuiApp) -> impl Iterator<Item = &'static str> {
    all_patches()
        .iter()
        .filter(|patch| app.selected_patches.contains(&patch.id))
        .map(|patch| patch.name)
}

fn colored_mods(app: &GuiApp) -> impl Iterator<Item = (&str, [u8; 3])> {
    app.color_mods
        .iter()
        .filter(|entry| entry.enabled)
        .map(|entry| (entry.stat_id.as_str(), entry.color))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use tiny_poe2smoother::patches::default_color_mods;

    fn applied_app(patches: &[PatchId]) -> GuiApp {
        let mut app = GuiApp {
            selected_patches: patches.iter().copied().collect(),
            ..GuiApp::default()
        };
        app.applied = Some(AppliedSettings::of(&app));
        app
    }

    fn unchanged(app: &GuiApp) -> bool {
        app.applied.as_ref().unwrap().matches(app)
    }

    #[test]
    fn every_kind_of_edit_counts_until_it_is_undone() {
        type Edit = fn(&mut GuiApp);
        let edits: [(PatchId, Edit, Edit); 9] = [
            (PatchId::Camera, |app| app.zoom = 2.8, |app| app.zoom = 2.4),
            (
                PatchId::Minimap,
                |app| app.minimap.reveal = 1.0,
                |app| app.minimap = MinimapStyle::DEFAULT,
            ),
            (
                PatchId::Atmosphere,
                |app| app.options.set(PatchId::Atmosphere, "fog", false),
                |app| app.options.set(PatchId::Atmosphere, "fog", true),
            ),
            (
                PatchId::MonsterIcons,
                |app| app.monster_icons.rare = app.monster_icons.normal,
                |app| app.monster_icons = MonsterIconStyle::DEFAULT,
            ),
            (
                PatchId::ObjectIcons,
                |app| app.object_icons.ritual = app.object_icons.exits,
                |app| app.object_icons = ObjectIconStyle::DEFAULT,
            ),
            (
                PatchId::AtlasNodes,
                |app| app.atlas.nodes.clear(),
                |app| app.atlas = AtlasHighlight::default(),
            ),
            (
                PatchId::ColorMods,
                |app| app.color_mods[0].color = [1, 2, 3],
                |app| app.color_mods = default_color_mods(),
            ),
            (
                PatchId::Effects,
                |app| {
                    app.monster_overrides
                        .insert("boghulk".to_string(), EffectLevel::Full);
                },
                |app| app.monster_overrides.clear(),
            ),
            (
                PatchId::MtxSoft,
                |app| {
                    app.kept_mtx.insert("spells/a".to_string());
                },
                |app| app.kept_mtx.clear(),
            ),
        ];
        for (patch, edit, undo) in edits {
            let mut app = applied_app(&[patch]);
            assert!(unchanged(&app), "{patch:?}");
            edit(&mut app);
            assert!(!unchanged(&app), "{patch:?}");
            undo(&mut app);
            assert!(unchanged(&app), "{patch:?}");

            let mut off = applied_app(&[PatchId::Shadow]);
            edit(&mut off);
            assert!(unchanged(&off), "{patch:?} is off");
            off.selected_patches.insert(patch);
            assert!(!unchanged(&off), "{patch:?} was turned on");
        }
    }

    #[test]
    fn picks_an_apply_ignores_do_not_count() {
        let mut app = applied_app(&[PatchId::ObjectIcons, PatchId::ColorMods, PatchId::MtxSoft]);
        app.object_icons.landmarks = app.object_icons.exits;
        app.color_mods.reverse();
        app.kept_mtx.insert("town_portals/blue".to_string());
        assert!(unchanged(&app));

        app.options.set(PatchId::ObjectIcons, "landmarks", true);
        assert!(!unchanged(&app));
    }

    #[test]
    fn turning_everything_off_counts() {
        let mut app = applied_app(&[PatchId::Shadow]);
        app.selected_patches = HashSet::new();
        assert!(!unchanged(&app));
    }
}
