use super::atlas_nodes::{self, plan_atlas_nodes};
use super::catalog::{PatchChange, PatchId, PatchParams, PatchSet, patch_label};
use super::color_mods::ColorMatcher;
use super::effect_dependencies::resolve_full_effect_dependencies;
use super::effect_skills::EffectsFilter;
use super::monster_effects::resolve_full_monster_effect_paths;
use super::monster_icons::{MonsterPlan, MonsterScripts, plan_monster_scripts};
use super::mtx_effects::kept_mtx_paths;
use super::object_icons::{
    ObjectPlan, Templates, load_templates, plan_object_icons, wants_object_icons,
};
use super::targeting::{
    effects_targets_path, exact_patch_targets, is_loading_screen_gear, patch_applies_path,
    patch_targets_path,
};
use super::transform::{TransformCtx, gears_unsupported, transform};
use crate::bundle::{BundleFile, BundleIndex, BundleStore};
use anyhow::{Result, anyhow};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

pub fn compute_patch_set(
    store: &BundleStore,
    index: &BundleIndex,
    patches: &[PatchId],
    params: &PatchParams,
) -> Result<PatchSet> {
    crate::timing!("patch_scan_compute");

    let patches = unique_patches(patches);
    let color_matcher = ColorMatcher::new(&params.color_mods);
    // Only resolved when needed so the default path skips the extra reads.
    let protects_visuals =
        patches.contains(&PatchId::Effects) || patches.contains(&PatchId::Particles);
    let mut full_paths = if protects_visuals {
        resolve_full_monster_effect_paths(store, index, &params.monster_effects)?
    } else {
        BTreeSet::new()
    };
    let keeps_mtx = patches.contains(&PatchId::MtxSoft) && !params.kept_mtx.is_empty();
    if keeps_mtx {
        full_paths.extend(kept_mtx_paths(index.paths(), &params.kept_mtx));
    }
    let mut effects_filter = EffectsFilter::new(&params.effect_skills, full_paths);
    if (protects_visuals || keeps_mtx)
        && let Some(filter) = effects_filter.as_mut()
    {
        let dependencies = resolve_full_effect_dependencies(store, index, filter)?;
        filter.protect_paths(dependencies);
    }
    let wants_objects = patches.contains(&PatchId::ObjectIcons);
    let wants_monsters =
        patches.contains(&PatchId::MonsterIcons) || patches.contains(&PatchId::Corpses);
    let scripts = MonsterScripts::selected(&patches, &params.options);
    let (objects, monsters) = {
        let templates = if (wants_objects && wants_object_icons(&params.options)) || scripts.any() {
            load_templates(store, index)?
        } else {
            Templates::default()
        };
        (
            wants_objects.then(|| {
                plan_object_icons(
                    store,
                    index,
                    &templates,
                    &params.options,
                    &params.object_icons,
                )
            }),
            wants_monsters
                .then(|| plan_monster_scripts(&templates, scripts))
                .transpose()?,
        )
    };
    let atlas = patches
        .contains(&PatchId::AtlasNodes)
        .then(|| plan_atlas_nodes(store, index, &params.atlas))
        .transpose()?;
    let ctx = TransformCtx {
        zoom: params.zoom,
        minimap: &params.minimap,
        monster_icons: &params.monster_icons,
        monsters: monsters.as_ref(),
        objects: objects.as_ref(),
        atlas: atlas.as_ref(),
        options: &params.options,
        color: color_matcher.as_ref(),
        effects: effects_filter.as_ref(),
    };
    let targets = Filters {
        effects: effects_filter.as_ref(),
        objects: objects.as_ref(),
        monsters: monsters.as_ref(),
        gears: params.options.enabled(PatchId::LoadingScreen, "gears"),
    };
    let candidates = collect_patch_targets(index, &patches, targets)?;
    let candidates = dedup_candidates(candidates);
    let passes = transform_passes(&patches);

    crate::timing!("bundle_read_transform");
    let files: Vec<BundleFile> = candidates.iter().map(|(_, file)| *file).collect();
    // Transform each file as it is decoded, so only changed bytes stay in memory.
    let transformed = store.visit_files_batch(index, &files, |i, mut bytes| {
        let path = &candidates[i].0;
        let mut changed = false;
        for &patch in &passes {
            if patch_applies_path(patch, path) {
                let after = transform(patch, path, &bytes, ctx)?;
                if after != bytes {
                    bytes = after;
                    changed = true;
                }
            }
        }
        Ok(changed.then_some(bytes))
    })?;

    build_patch_set_from_transformed(index, &candidates, transformed)
}

/// Both monster script patches share one transform, so it runs once per file.
fn transform_passes(patches: &[PatchId]) -> Vec<PatchId> {
    let both = patches.contains(&PatchId::MonsterIcons);
    patches
        .iter()
        .copied()
        .filter(|&patch| !(both && patch == PatchId::Corpses))
        .collect()
}

/// Narrow patches to the files their settings pick.
#[derive(Clone, Copy, Default)]
struct Filters<'a> {
    effects: Option<&'a EffectsFilter>,
    objects: Option<&'a ObjectPlan>,
    monsters: Option<&'a MonsterPlan>,
    gears: bool,
}

#[cfg(test)]
impl<'a> Filters<'a> {
    const fn effects(filter: &'a EffectsFilter) -> Self {
        Self {
            effects: Some(filter),
            objects: None,
            monsters: None,
            gears: false,
        }
    }

    const fn monsters(plan: &'a MonsterPlan) -> Self {
        Self {
            effects: None,
            objects: None,
            monsters: Some(plan),
            gears: false,
        }
    }
}

fn collect_patch_targets(
    index: &BundleIndex,
    patches: &[PatchId],
    filters: Filters<'_>,
) -> Result<Vec<(String, BundleFile)>> {
    let patches = unique_patches(patches);
    let Filters {
        effects,
        objects,
        monsters,
        gears,
    } = filters;
    // Full folders are never read.
    let targets_path = |patch: PatchId, path: &str| match patch {
        PatchId::ObjectIcons => {
            patch_targets_path(patch, path) && objects.is_some_and(|plan| plan.targets(path))
        }
        PatchId::MonsterIcons | PatchId::Corpses => {
            patch_targets_path(patch, path) && monsters.is_some_and(|plan| plan.targets(path))
        }
        PatchId::Effects => effects_targets_path(path, effects),
        PatchId::Particles => {
            patch_targets_path(patch, path)
                && effects.is_none_or(|filter| {
                    filter.level_for(path) != super::effect_skills::EffectLevel::Full
                })
        }
        PatchId::LoadingScreen => {
            patch_targets_path(patch, path) && (gears || !is_loading_screen_gear(path))
        }
        _ => patch_targets_path(patch, path),
    };
    let mut targets: HashMap<PatchId, Vec<(String, BundleFile)>> = patches
        .iter()
        .copied()
        .map(|patch| (patch, Vec::new()))
        .collect();

    let mut broad_patches = Vec::new();
    for &patch in &patches {
        let exact_targets = exact_patch_targets(patch);
        if exact_targets.is_empty() {
            broad_patches.push(patch);
            continue;
        }
        for path in exact_targets
            .iter()
            .filter(|path| targets_path(patch, path))
        {
            if let Some(file) = index.file_by_path(path) {
                targets
                    .entry(patch)
                    .or_default()
                    .push(((*path).to_string(), file));
            } else if is_loading_screen_gear(path) {
                return Err(gears_unsupported(path, "is missing"));
            } else if patch == PatchId::AtlasNodes {
                return Err(atlas_nodes::unsupported(path, "is missing"));
            } else if patch == PatchId::LoadingScreen {
                return Err(no_matching_files(patch));
            }
        }
    }

    if !broad_patches.is_empty() {
        for entry in index
            .matching_paths_by(|path| broad_patches.iter().any(|patch| targets_path(*patch, path)))
        {
            for patch in &broad_patches {
                if targets_path(*patch, &entry.path) {
                    targets
                        .entry(*patch)
                        .or_default()
                        .push((entry.path.clone(), entry.file));
                }
            }
        }
    }

    let mut candidates = Vec::new();
    for &patch in &patches {
        let patch_targets = targets.remove(&patch).unwrap_or_default();
        if patch_targets.is_empty() {
            let full_filter_removed_all_effects =
                matches!(patch, PatchId::Effects | PatchId::Particles)
                    && effects.is_some_and(EffectsFilter::has_full)
                    && index.paths().iter().any(|path| {
                        patch_targets_path(patch, path) && index.file_by_path(path).is_some()
                    });
            if full_filter_removed_all_effects {
                continue;
            }
            return Err(no_matching_files(patch));
        }
        candidates.extend(patch_targets);
    }
    Ok(candidates)
}

fn no_matching_files(patch: PatchId) -> anyhow::Error {
    anyhow!(
        "patch '{}' has no matching files in this game version.\n\
         Verify game files or wait for a tiny-poe2smoother update",
        patch_label(patch)
    )
}

pub(crate) fn unique_patches(patches: &[PatchId]) -> Vec<PatchId> {
    let mut selected = HashSet::new();
    let mut ordered_unique = Vec::new();
    for patch in patches {
        if selected.insert(*patch) {
            ordered_unique.push(*patch);
        }
    }
    ordered_unique
}

fn build_patch_set_from_transformed(
    index: &BundleIndex,
    candidates: &[(String, BundleFile)],
    transformed: Vec<Option<Vec<u8>>>,
) -> Result<PatchSet> {
    let mut changes = Vec::new();
    let mut replacements: HashMap<String, Vec<(BundleFile, Vec<u8>)>> = HashMap::new();
    for ((path, file), bytes) in candidates.iter().zip(transformed) {
        if let Some(bytes) = bytes {
            let bundle_name = index.bundle_name(file.bundle_index)?;
            changes.push(PatchChange {
                path: path.clone(),
                bundle_name: bundle_name.to_string(),
                old_size: file.size as usize,
                new_size: bytes.len(),
            });
            replacements
                .entry(bundle_name.to_string())
                .or_default()
                .push((*file, bytes));
        }
    }

    Ok(PatchSet {
        changes,
        replacements,
    })
}

#[cfg(test)]
fn build_patch_set_from_changed(
    index: &BundleIndex,
    candidates: &[(String, BundleFile)],
    file_data: &mut BTreeMap<String, Vec<u8>>,
    changed: &BTreeMap<String, bool>,
) -> Result<PatchSet> {
    let mut changes = Vec::new();
    let mut replacements: HashMap<String, Vec<(BundleFile, Vec<u8>)>> = HashMap::new();
    for (path, file) in candidates {
        if *changed.get(path).unwrap_or(&false) {
            let bytes = file_data
                .remove(path)
                .ok_or_else(|| anyhow::anyhow!("changed patch target bytes missing: {path}"))?;
            let bundle_name = index.bundle_name(file.bundle_index)?;
            changes.push(PatchChange {
                path: path.clone(),
                bundle_name: bundle_name.to_string(),
                old_size: file.size as usize,
                new_size: bytes.len(),
            });
            replacements
                .entry(bundle_name.to_string())
                .or_default()
                .push((*file, bytes));
        }
    }

    Ok(PatchSet {
        changes,
        replacements,
    })
}

fn dedup_candidates(candidates: Vec<(String, BundleFile)>) -> Vec<(String, BundleFile)> {
    candidates
        .into_iter()
        .collect::<BTreeMap<_, _>>()
        .into_iter()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::atlas_nodes::ATLAS_NODE_TARGETS;
    use super::super::targeting::LOADING_SCREEN_GEARS;
    use super::*;

    #[test]
    fn changed_replacements_are_built_once_per_target_path() {
        let index = BundleIndex::for_test_paths(&[(
            "metadata/environmentsettings/test.env",
            "env.bundle.bin",
            6,
        )]);
        let file = index
            .file_by_path("metadata/environmentsettings/test.env")
            .unwrap();
        let candidates = vec![("metadata/environmentsettings/test.env".to_string(), file)];
        let mut file_data = BTreeMap::from([(
            "metadata/environmentsettings/test.env".to_string(),
            b"changed".to_vec(),
        )]);
        let changed = BTreeMap::from([("metadata/environmentsettings/test.env".to_string(), true)]);

        let patch_set =
            build_patch_set_from_changed(&index, &candidates, &mut file_data, &changed).unwrap();

        assert_eq!(patch_set.changes.len(), 1);
        assert_eq!(
            patch_set.replacements.get("env.bundle.bin").map(Vec::len),
            Some(1)
        );
    }

    #[test]
    fn duplicate_patch_candidates_collapse_to_one_target() {
        let file = BundleFile::for_test(6);
        let candidates = dedup_candidates(vec![
            ("metadata/environmentsettings/test.env".to_string(), file),
            ("metadata/environmentsettings/test.env".to_string(), file),
        ]);

        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].0, "metadata/environmentsettings/test.env");
    }

    #[test]
    fn duplicate_selected_patches_do_not_create_missing_target_errors() {
        let index =
            BundleIndex::for_test_paths(&[("metadata/environmentsettings/test.env", "env", 12)]);

        let candidates = collect_patch_targets(
            &index,
            &[PatchId::Atmosphere, PatchId::Atmosphere],
            Filters::default(),
        )
        .unwrap();
        let candidates = dedup_candidates(candidates);

        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].0, "metadata/environmentsettings/test.env");
    }

    #[test]
    fn broad_environment_patches_share_one_target_scan_result() {
        let index = BundleIndex::for_test_paths(&[
            ("metadata/environmentsettings/test.env", "env", 12),
            ("metadata/environmentsettings/ignored.txt", "env", 12),
        ]);

        let candidates = collect_patch_targets(
            &index,
            &[PatchId::Atmosphere, PatchId::Shadow, PatchId::Light],
            Filters::default(),
        )
        .unwrap();
        let candidates = dedup_candidates(candidates);

        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].0, "metadata/environmentsettings/test.env");
    }

    #[test]
    fn direct_patch_targets_must_match_exact_paths() {
        let index = BundleIndex::for_test_paths(&[
            ("shaders/minimap_visibility_pixel.hlsl", "shader", 12),
            ("x/shaders/minimap_blending_pixel.hlsl", "shader", 12),
            (
                "metadata/materials/environment/worldmap/worldmap_fogofwar.fxgraph",
                "atlas",
                12,
            ),
        ]);

        let candidates = collect_patch_targets(
            &index,
            &[PatchId::Minimap, PatchId::AtlasFog],
            Filters::default(),
        )
        .unwrap();
        let paths = candidates
            .into_iter()
            .map(|(path, _)| path)
            .collect::<Vec<_>>();

        assert_eq!(
            paths,
            vec![
                "shaders/minimap_visibility_pixel.hlsl",
                "metadata/materials/environment/worldmap/worldmap_fogofwar.fxgraph",
            ]
        );
    }

    #[test]
    fn loading_screen_targets_its_gears_only_when_checked() {
        const UI: &str = "metadata/ui/loadingstate/arealoadingscreen.ui";
        let targets: Vec<&str> = std::iter::once(UI).chain(LOADING_SCREEN_GEARS).collect();
        let all: Vec<(&str, &str, u32)> = targets.iter().map(|&path| (path, "ui", 12)).collect();
        let index = BundleIndex::for_test_paths(&all);
        let paths = |filters: Filters<'_>| -> Vec<String> {
            collect_patch_targets(&index, &[PatchId::LoadingScreen], filters)
                .unwrap()
                .into_iter()
                .map(|(path, _)| path)
                .collect()
        };
        assert_eq!(paths(Filters::default()), [UI]);
        let gears = Filters {
            gears: true,
            ..Filters::default()
        };
        assert_eq!(paths(gears), targets);

        for missing in LOADING_SCREEN_GEARS {
            let without: Vec<_> = all
                .iter()
                .copied()
                .filter(|&(path, ..)| path != missing)
                .collect();
            let index = BundleIndex::for_test_paths(&without);
            assert!(
                collect_patch_targets(&index, &[PatchId::LoadingScreen], Filters::default())
                    .is_ok()
            );
            let err = collect_patch_targets(&index, &[PatchId::LoadingScreen], gears)
                .unwrap_err()
                .to_string();
            assert_eq!(
                err,
                format!(
                    "{missing} is missing.\nThis game version is not supported yet. Turn off Gears in \"Hide loading screen art\" or wait for a tiny-poe2smoother update"
                )
            );
        }

        let index = BundleIndex::for_test_paths(&all[1..]);
        for filters in [Filters::default(), gears] {
            let err = collect_patch_targets(&index, &[PatchId::LoadingScreen], filters)
                .unwrap_err()
                .to_string();
            assert!(
                err.starts_with("patch 'loading-screen' has no matching files"),
                "{err}"
            );
        }
    }

    /// A node pointing at a frame row that was never added could crash the game.
    #[test]
    fn atlas_nodes_need_every_file() {
        let all = ATLAS_NODE_TARGETS.map(|path| (path, "atlas", 12));
        let collect = |files: &[(&str, &str, u32)]| {
            let index = BundleIndex::for_test_paths(files);
            collect_patch_targets(&index, &[PatchId::AtlasNodes], Filters::default())
        };
        assert_eq!(collect(&all).unwrap().len(), 4);
        for missing in ATLAS_NODE_TARGETS {
            let rest: Vec<_> = all
                .iter()
                .copied()
                .filter(|&(path, ..)| path != missing)
                .collect();
            let err = collect(&rest).unwrap_err().to_string();
            assert!(err.starts_with(&format!("{missing} is missing.")), "{err}");
        }
    }

    #[test]
    fn missing_selected_patch_target_still_errors() {
        let index =
            BundleIndex::for_test_paths(&[("metadata/environmentsettings/test.env", "env", 12)]);

        let err =
            collect_patch_targets(&index, &[PatchId::Minimap], Filters::default()).unwrap_err();

        assert!(
            err.to_string()
                .contains("patch 'minimap' has no matching files")
        );
    }

    #[test]
    fn capture_driven_patches_discover_expected_path_families() {
        let index = BundleIndex::for_test_paths(&[
            (
                "metadata/effects/spells/fireball/fireball.ao",
                "effects",
                12,
            ),
            (
                "metadata/effects/spells/monsters_effects/boss/roar.aoc",
                "monster",
                12,
            ),
            (
                "metadata/effects/microtransactions/portal/portal.pet",
                "mtx",
                12,
            ),
            ("metadata/monsters/foo/bar.ot", "monster", 12),
            // Particle data under a skill dir isn't a sound target.
            (
                "metadata/effects/spells/fireball/fireball.pet",
                "effects",
                12,
            ),
        ]);

        let candidates = collect_patch_targets(
            &index,
            &[
                PatchId::SkillSounds,
                PatchId::MonsterSounds,
                PatchId::MtxSoft,
            ],
            Filters::default(),
        )
        .unwrap();
        let paths = dedup_candidates(candidates)
            .into_iter()
            .map(|(path, _)| path)
            .collect::<Vec<_>>();

        assert!(paths.contains(&"metadata/effects/spells/fireball/fireball.ao".to_string()));
        assert!(
            paths.contains(&"metadata/effects/spells/monsters_effects/boss/roar.aoc".to_string())
        );
        assert!(
            paths.contains(&"metadata/effects/microtransactions/portal/portal.pet".to_string())
        );
        assert!(paths.contains(&"metadata/monsters/foo/bar.ot".to_string()));
        // Sound patches take .ao, .aoc, .ot, and .otc files, never particle .pet files.
        assert!(!paths.contains(&"metadata/effects/spells/fireball/fireball.pet".to_string()));
    }

    #[test]
    fn per_skill_levels_filter_effect_target_collection() {
        use super::super::effect_skills::{EffectLevel, EffectSkillOverride};

        let index = BundleIndex::for_test_paths(&[
            (
                "metadata/effects/spells/cold_herald_of_ice/ao/ice_explosion.ao",
                "effects",
                12,
            ),
            (
                "metadata/effects/spells/cold_herald_of_ice/epk/buff.epk",
                "effects",
                12,
            ),
            (
                "metadata/effects/spells/cold_herald_of_ice/fx/burst.pet",
                "effects",
                12,
            ),
            (
                "metadata/effects/spells/fireball/fireball.ao",
                "effects",
                12,
            ),
            ("metadata/effects/spells/arc_02/arc.aoc", "effects", 12),
            ("metadata/effects/spells/arc_02/beam.trl", "effects", 12),
        ]);
        let filter = EffectsFilter::new(
            &[
                EffectSkillOverride {
                    folder: "cold_herald_of_ice".to_string(),
                    level: EffectLevel::Reduced,
                },
                EffectSkillOverride {
                    folder: "fireball".to_string(),
                    level: EffectLevel::Full,
                },
            ],
            BTreeSet::new(),
        )
        .unwrap();

        let candidates =
            collect_patch_targets(&index, &[PatchId::Effects], Filters::effects(&filter)).unwrap();
        let paths = dedup_candidates(candidates)
            .into_iter()
            .map(|(path, _)| path)
            .collect::<Vec<_>>();

        assert!(paths.contains(
            &"metadata/effects/spells/cold_herald_of_ice/ao/ice_explosion.ao".to_string()
        ));
        assert!(paths.contains(&"metadata/effects/spells/arc_02/arc.aoc".to_string()));
        // Full folders are never read. Unlisted folders keep the .ao/.aoc rule.
        assert!(!paths.contains(&"metadata/effects/spells/fireball/fireball.ao".to_string()));
        assert!(
            !paths.contains(&"metadata/effects/spells/cold_herald_of_ice/epk/buff.epk".to_string())
        );
        assert!(
            !paths.contains(&"metadata/effects/spells/cold_herald_of_ice/fx/burst.pet".to_string())
        );
        assert!(!paths.contains(&"metadata/effects/spells/arc_02/beam.trl".to_string()));
    }

    #[test]
    fn per_monster_paths_filter_effect_target_collection() {
        let kept = "metadata/effects/spells/monsters_effects/act3/anchoritemother/idle.ao";
        let index = BundleIndex::for_test_paths(&[
            (kept, "effects", 12),
            (
                "metadata/effects/spells/monsters_effects/act3/anchoritemother/death.ao",
                "effects",
                12,
            ),
            (
                "metadata/effects/spells/fireball/fireball.ao",
                "effects",
                12,
            ),
        ]);
        let filter = EffectsFilter::new(&[], BTreeSet::from([kept.to_string()])).unwrap();

        let candidates = collect_patch_targets(
            &index,
            &[PatchId::Effects, PatchId::MonsterSounds],
            Filters::effects(&filter),
        )
        .unwrap();
        let mut effects_paths = Vec::new();
        let mut all_paths = Vec::new();
        for (path, _) in candidates {
            if effects_targets_path(&path, Some(&filter)) {
                effects_paths.push(path.clone());
            }
            all_paths.push(path);
        }

        // The kept monster drops out of Effects but still flows to MonsterSounds.
        assert!(!effects_paths.contains(&kept.to_string()));
        assert!(all_paths.contains(&kept.to_string()));
        assert!(effects_paths.contains(
            &"metadata/effects/spells/monsters_effects/act3/anchoritemother/death.ao".to_string()
        ));
        assert!(
            effects_paths.contains(&"metadata/effects/spells/fireball/fireball.ao".to_string())
        );
    }

    #[test]
    fn full_skill_folders_still_flow_to_other_selected_patches() {
        use super::super::effect_skills::{EffectLevel, EffectSkillOverride};

        let index = BundleIndex::for_test_paths(&[
            (
                "metadata/effects/spells/fireball/fireball.ao",
                "effects",
                12,
            ),
            ("metadata/effects/spells/arc_02/arc.ao", "effects", 12),
        ]);
        let filter = EffectsFilter::new(
            &[EffectSkillOverride {
                folder: "fireball".to_string(),
                level: EffectLevel::Full,
            }],
            BTreeSet::new(),
        )
        .unwrap();

        let candidates = collect_patch_targets(
            &index,
            &[PatchId::Effects, PatchId::SkillSounds],
            Filters::effects(&filter),
        )
        .unwrap();
        let paths = dedup_candidates(candidates)
            .into_iter()
            .map(|(path, _)| path)
            .collect::<Vec<_>>();

        // SkillSounds still collects the Full folder's .ao. The Effects transform passes it through.
        assert!(paths.contains(&"metadata/effects/spells/fireball/fireball.ao".to_string()));
        assert!(paths.contains(&"metadata/effects/spells/arc_02/arc.ao".to_string()));
    }

    #[test]
    fn all_full_effect_selection_is_a_valid_noop() {
        use super::super::effect_skills::{EffectLevel, EffectSkillOverride};

        let index = BundleIndex::for_test_paths(&[(
            "metadata/effects/spells/fireball/fireball.ao",
            "effects",
            12,
        )]);
        let filter = EffectsFilter::new(
            &[EffectSkillOverride {
                folder: "fireball".to_string(),
                level: EffectLevel::Full,
            }],
            BTreeSet::new(),
        )
        .unwrap();

        assert!(
            collect_patch_targets(&index, &[PatchId::Effects], Filters::effects(&filter))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn full_effect_selection_without_base_targets_reports_game_version_error() {
        use super::super::effect_skills::{EffectLevel, EffectSkillOverride};

        let index = BundleIndex::for_test_paths(&[("metadata/unrelated/file.ao", "unrelated", 12)]);
        let filter = EffectsFilter::new(
            &[EffectSkillOverride {
                folder: "fireball".to_string(),
                level: EffectLevel::Full,
            }],
            BTreeSet::new(),
        )
        .unwrap();

        let err = collect_patch_targets(&index, &[PatchId::Effects], Filters::effects(&filter))
            .unwrap_err();

        let msg = err.to_string();
        assert!(msg.contains("no matching files in this game version"));
        assert!(!msg.contains("keep original visuals"));
    }

    #[test]
    fn sound_patch_skips_character_selection_assets() {
        let startup_scene = "Metadata/Terrain/CharacterSelection/CharacterSelectionGallows/Gallows_MainBuilding_fx.ao";
        let index = BundleIndex::for_test_paths(&[
            (startup_scene, "startup", 12),
            ("metadata/terrain/trees/tree.ao", "terrain", 12),
        ]);

        let candidates =
            collect_patch_targets(&index, &[PatchId::DisableSounds], Filters::default()).unwrap();
        let paths = dedup_candidates(candidates)
            .into_iter()
            .map(|(path, _)| path)
            .collect::<Vec<_>>();

        assert!(!paths.contains(&startup_scene.to_string()));
        assert!(paths.contains(&"metadata/terrain/trees/tree.ao".to_string()));
    }

    const MONSTER_FIXTURE: &[(&str, &str)] = &[
        (
            "metadata/monsters/monster.ot",
            "version 3\r\nabstract\r\nextends \"nothing\"\r\n\r\nPositioned {}\r\nBaseEvents {}\r\nLife {}\r\nActor {}\r\nFunctions {}\r\n\r\nclient\r\n{\r\n\tRender\r\n\t{\r\n\t}\r\n}\r\n",
        ),
        (
            "metadata/monsters/child.ot",
            "version 3\r\nextends \"Metadata/Monsters/Monster\"\r\n\r\nclient\r\n{\r\n\tLife\r\n\t{\r\n\t\ton_death = { Bar(); }\r\n\t}\r\n}\r\n",
        ),
        (
            "metadata/monsters/walker.ot",
            "version 3\r\nextends \"Metadata/Monsters/Monster\"\r\n\r\nclient\r\n{\r\n\tBaseEvents\r\n\t{\r\n\t\ton_delete = { Qux(); }\r\n\t}\r\n}\r\n",
        ),
        (
            "metadata/monsters/ghoul.ot",
            "version 3\r\nextends \"Metadata/Monsters/Monster\"\r\n\r\nclient\r\n{\r\n\tActor\r\n\t{\r\n\t\ton_start_Revive = { Rise(); }\r\n\t}\r\n}\r\n",
        ),
        (
            "metadata/monsters/vaalconstructs/vaalconstructrevivebase.ot",
            MONSTER_MIXIN,
        ),
        (
            "metadata/monsters/leagueabyss/abyssmonsterbase.ot",
            MONSTER_MIXIN,
        ),
        (
            "metadata/monsters/necromancerremakebook/znecromancerrevivebase.ot",
            MONSTER_MIXIN,
        ),
        (
            "metadata/monsters/leagueexpeditionnew/expedition2/expedition2monsteraddon.ot",
            MONSTER_MIXIN,
        ),
        (
            "metadata/chests/chest.ot",
            "version 3\r\nextends \"nothing\"\r\n\r\nclient\r\n{\r\n\tLife\r\n\t{\r\n\t\ton_death = { C(); }\r\n\t}\r\n}\r\n",
        ),
    ];
    const MONSTER_MIXIN: &str = "version 3\r\nabstract\r\nextends \"nothing\"\r\n\r\nclient\r\n{\r\n\tLife\r\n\t{\r\n\t\ton_revive = { Glow(); }\r\n\t}\r\n}\r\n";
    const CORPSE_TARGETS: [&str; 7] = [
        "metadata/monsters/child.ot",
        "metadata/monsters/ghoul.ot",
        "metadata/monsters/leagueabyss/abyssmonsterbase.ot",
        "metadata/monsters/leagueexpeditionnew/expedition2/expedition2monsteraddon.ot",
        "metadata/monsters/monster.ot",
        "metadata/monsters/necromancerremakebook/znecromancerrevivebase.ot",
        "metadata/monsters/vaalconstructs/vaalconstructrevivebase.ot",
    ];

    #[test]
    fn corpses_target_monster_ot_planned_types_and_mixins() {
        let templates = Templates::from_texts(MONSTER_FIXTURE);
        let plan = plan_monster_scripts(
            &templates,
            MonsterScripts {
                icons: false,
                corpses: true,
            },
        )
        .unwrap();
        let mut entries: Vec<(&str, &str, u32)> = MONSTER_FIXTURE
            .iter()
            .map(|(path, _)| (*path, "monsters", 12))
            .collect();
        entries.push(("metadata/monsters/notes.txt", "monsters", 12));
        let index = BundleIndex::for_test_paths(&entries);
        for patches in [
            &[PatchId::Corpses][..],
            &[PatchId::MonsterIcons, PatchId::Corpses],
        ] {
            let candidates = collect_patch_targets(&index, patches, Filters::monsters(&plan));
            let paths: Vec<String> = dedup_candidates(candidates.unwrap())
                .into_iter()
                .map(|(path, _)| path)
                .collect();
            assert_eq!(paths, CORPSE_TARGETS, "{patches:?}");
        }
    }

    #[test]
    fn both_monster_patches_share_one_pass() {
        use PatchId::{Camera, Corpses, MonsterIcons, MonsterSounds};
        assert_eq!(
            transform_passes(&[Corpses, MonsterSounds, Camera]),
            [Corpses, MonsterSounds, Camera]
        );
        assert_eq!(
            transform_passes(&[Corpses, MonsterSounds, MonsterIcons, Camera]),
            [MonsterSounds, MonsterIcons, Camera]
        );
        assert_eq!(transform_passes(&[MonsterIcons, Corpses]), [MonsterIcons]);
    }

    #[test]
    fn both_monster_patches_write_each_file_once_in_either_order() {
        use crate::bundle::pack_uncompressed_bundle;
        use crate::patches::text::{decode_utf16, encode_utf16_bom};
        let temp = tempfile::tempdir().unwrap();
        let bundle_dir = temp.path().join("Bundles2");
        std::fs::create_dir(&bundle_dir).unwrap();
        let names: Vec<String> = (0..MONSTER_FIXTURE.len())
            .map(|i| format!("monsters{i}"))
            .collect();
        let mut entries = Vec::new();
        for ((path, text), name) in MONSTER_FIXTURE.iter().zip(&names) {
            let bytes = encode_utf16_bom(text);
            std::fs::write(
                bundle_dir.join(format!("{name}.bundle.bin")),
                pack_uncompressed_bundle(&bytes).unwrap(),
            )
            .unwrap();
            entries.push((*path, name.as_str(), bytes.len() as u32));
        }
        let index = BundleIndex::for_test_paths(&entries);
        let store = BundleStore::new(temp.path());
        let run = |patches: &[PatchId]| -> BTreeMap<String, String> {
            let set = compute_patch_set(&store, &index, patches, &PatchParams::default()).unwrap();
            set.changes
                .iter()
                .map(|change| {
                    let file = index.file_by_path(&change.path).unwrap();
                    let (_, bytes) = set.replacements[&change.bundle_name]
                        .iter()
                        .find(|(other, _)| other.hash == file.hash)
                        .unwrap();
                    (change.path.clone(), decode_utf16(bytes).unwrap())
                })
                .collect()
        };
        let both = run(&[PatchId::MonsterIcons, PatchId::Corpses]);
        assert_eq!(run(&[PatchId::Corpses, PatchId::MonsterIcons]), both);
        let mut paths: Vec<&str> = both.keys().map(String::as_str).collect();
        paths.retain(|path| *path != "metadata/monsters/walker.ot");
        assert_eq!(paths, CORPSE_TARGETS);
        let child = &both["metadata/monsters/child.ot"];
        assert_eq!(
            child
                .matches("Call( tps_icon_clear ); Call( tps_corpse_hide );")
                .count(),
            1,
            "{child}"
        );
        assert_eq!(
            both["metadata/monsters/monster.ot"]
                .matches("tps_corpse_hide =")
                .count(),
            1
        );

        let corpses = run(&[PatchId::Corpses]);
        assert_eq!(
            corpses.keys().map(String::as_str).collect::<Vec<_>>(),
            CORPSE_TARGETS
        );
        assert!(corpses.values().all(|text| !text.contains("tps_icon")));
        let icons = run(&[PatchId::MonsterIcons]);
        assert!(icons.values().all(|text| !text.contains("tps_corpse")));
        assert!(icons.contains_key("metadata/monsters/walker.ot"));
        assert!(!icons.contains_key("metadata/monsters/ghoul.ot"));
    }

    #[test]
    fn kept_ground_preserves_transitive_particles_while_other_effects_are_reduced() {
        use crate::bundle::pack_uncompressed_bundle;
        use crate::patches::text::encode_utf16_bom;
        use crate::patches::{EffectLevel, EffectSkillOverride};
        let temp = tempfile::tempdir().unwrap();
        let bundle_dir = temp.path().join("Bundles2");
        std::fs::create_dir(&bundle_dir).unwrap();
        let effect = |reference: &str| {
            encode_utf16_bom(&format!(
                "version 3\nclient\n{{\nParticleEffects\n{{\n filename = \"{reference}\"\n}}\n}}"
            ))
        };
        let sources = [
            (
                "metadata/effects/spells/ground_effects_v3/burning/burning_grd.ao",
                effect("Metadata/Effects/Spells/shared/burning.epk"),
            ),
            (
                "metadata/effects/spells/shared/burning.epk",
                b"Metadata/Effects/Spells/shared/child.ao".to_vec(),
            ),
            (
                "metadata/effects/spells/shared/child.ao",
                effect("Metadata/Particles/ground_effects_v3/burning/flames.pet"),
            ),
            (
                "metadata/particles/ground_effects_v3/burning/flames.pet",
                encode_utf16_bom("Metadata/Particles/shared/burning.trl"),
            ),
            (
                "metadata/particles/shared/burning.trl",
                encode_utf16_bom("Metadata/Effects/Spells/shared/burning.epk"),
            ),
            (
                "metadata/particles/unrelated/flames.pet",
                encode_utf16_bom("original particle"),
            ),
            (
                "metadata/effects/spells/cold_arcticarmour/arcticarmor.ao",
                effect("Metadata/Particles/ground_effects_v3/burning/flames.pet"),
            ),
            (
                "metadata/effects/spells/ground_effects_v3/shocked/ground.ao",
                effect("shock.pet"),
            ),
            (
                "metadata/effects/spells/crossbow_oilgrenade/oil.ao",
                effect("oil.pet"),
            ),
        ];
        let names: Vec<_> = (0..sources.len()).map(|i| format!("fixture{i}")).collect();
        for ((_, bytes), name) in sources.iter().zip(&names) {
            std::fs::write(
                bundle_dir.join(format!("{name}.bundle.bin")),
                pack_uncompressed_bundle(bytes).unwrap(),
            )
            .unwrap();
        }
        let entries: Vec<_> = sources
            .iter()
            .zip(&names)
            .map(|((path, bytes), name)| (*path, name.as_str(), bytes.len() as u32))
            .collect();
        let index = BundleIndex::for_test_paths(&entries);
        let store = BundleStore::new(temp.path());
        let params = PatchParams {
            effect_skills: vec![
                EffectSkillOverride {
                    folder: "ground_effects_v3/burning".into(),
                    level: EffectLevel::Full,
                },
                EffectSkillOverride {
                    folder: "crossbow_oilgrenade".into(),
                    level: EffectLevel::Full,
                },
            ],
            ..Default::default()
        };
        for patches in [
            vec![PatchId::Effects, PatchId::Particles],
            vec![PatchId::Particles, PatchId::Effects],
        ] {
            let result = compute_patch_set(&store, &index, &patches, &params).unwrap();
            let changed: BTreeSet<_> = result.changes.iter().map(|c| c.path.as_str()).collect();
            assert_eq!(
                changed,
                BTreeSet::from([
                    "metadata/particles/unrelated/flames.pet",
                    "metadata/effects/spells/cold_arcticarmour/arcticarmor.ao",
                    "metadata/effects/spells/ground_effects_v3/shocked/ground.ao",
                ])
            );
        }
        // Protection also holds with only Particles selected.
        let result = compute_patch_set(&store, &index, &[PatchId::Particles], &params).unwrap();
        assert_eq!(result.changes.len(), 1);
        assert_eq!(
            result.changes[0].path,
            "metadata/particles/unrelated/flames.pet"
        );
        // Removing the ground override reduces it again. The Oil Grenade override stays.
        let reduced = PatchParams {
            effect_skills: vec![params.effect_skills[1].clone()],
            ..Default::default()
        };
        let result = compute_patch_set(
            &store,
            &index,
            &[PatchId::Effects, PatchId::Particles],
            &reduced,
        )
        .unwrap();
        for path in [sources[0].0, sources[2].0, sources[3].0, sources[4].0] {
            assert!(result.changes.iter().any(|c| c.path == path), "{path}");
        }
    }
}
