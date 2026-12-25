use std::collections::HashSet;
use tiny_poe2smoother::patches::{PatchId, PatchOption, PatchOptions, patch_info, patch_options};

pub struct Group {
    pub key: &'static str,
    pub title: &'static str,
    pub settings: &'static [Setting],
}

pub struct Setting {
    pub patch: PatchId,
    pub part: Part,
    /// Extra lowercase words for search, such as the old names.
    pub aliases: &'static str,
}

/// Lighting is split across two groups, so a row can own only some of a patch's options.
#[derive(Clone, Copy)]
pub enum Part {
    Whole,
    Options {
        title: &'static str,
        hover: &'static str,
        keys: &'static [&'static str],
    },
}

impl Part {
    fn owns(self, key: &str) -> bool {
        match self {
            Self::Whole => true,
            Self::Options { keys, .. } => keys.contains(&key),
        }
    }
}

const fn whole(patch: PatchId, aliases: &'static str) -> Setting {
    Setting {
        patch,
        part: Part::Whole,
        aliases,
    }
}

pub const GROUPS: &[Group] = &[
    Group {
        key: "see-clearly",
        title: "See clearly",
        settings: &[
            whole(
                PatchId::Atmosphere,
                "atmosphere environment weather ambient particles",
            ),
            whole(
                PatchId::PostProcess,
                "post-process screen filters vignette depth of field desaturation bloom",
            ),
            Setting {
                patch: PatchId::Light,
                part: Part::Options {
                    title: "Brighten dark areas",
                    hover: "Lights up dark caves and night zones.",
                    keys: &["directional_light"],
                },
                aliases: "lighting brighter sun moon darkness",
            },
            whole(PatchId::Delirium, "delirium league"),
            whole(PatchId::Corpses, "corpses bodies dead death clutter"),
        ],
    },
    Group {
        key: "fewer-effects",
        title: "Fewer effects",
        settings: &[
            whole(PatchId::Effects, "effects skills monsters clutter"),
            whole(
                PatchId::MtxSoft,
                "mtx microtransactions cosmetics portals uniques",
            ),
        ],
    },
    Group {
        key: "more-fps",
        title: "More FPS",
        settings: &[
            whole(PatchId::Shadow, "shadows performance"),
            Setting {
                patch: PatchId::Light,
                part: Part::Options {
                    title: "Remove lighting extras",
                    hover: "Turn off lighting the game can run without.",
                    keys: &["player_light", "environment_mapping", "global_illumination"],
                },
                aliases: "lighting performance global illumination",
            },
            whole(PatchId::Particles, "particles zero performance"),
            whole(PatchId::BlackScreen, "black screen performance"),
        ],
    },
    Group {
        key: "map-camera",
        title: "Map and camera",
        settings: &[
            whole(PatchId::Camera, "camera zoom"),
            whole(PatchId::Minimap, "minimap map colors floor walls"),
            whole(
                PatchId::MonsterIcons,
                "minimap monster icons markers rare unique magic normal",
            ),
            whole(
                PatchId::ObjectIcons,
                "minimap object icons markers checkpoints waypoints exits essences strongboxes shrines breaches abyss expedition delirium ritual supplies supply chests conquerors vaal beacons temple atziri incursion boss rooms arenas landmarks secret rooms quest",
            ),
            whole(PatchId::AtlasFog, "atlas fog of war"),
            whole(
                PatchId::AtlasNodes,
                "atlas nodes maps color player hideouts grand mirror immured fury abyssal towers citadels",
            ),
        ],
    },
    Group {
        key: "items-ui",
        title: "Items and UI",
        settings: &[
            whole(PatchId::ColorMods, "color mods waystones tablets"),
            whole(
                PatchId::CompactModLines,
                "compact mod lines affix prefix suffix tier tooltip",
            ),
            whole(PatchId::MonsterHpBar, "monster health bars hp life"),
            whole(
                PatchId::LoadingScreen,
                "loading screens art picture background tips hints area name gears spinner",
            ),
        ],
    },
    Group {
        key: "sound",
        title: "Sound",
        settings: &[
            whole(PatchId::DisableSounds, "audio sounds disable"),
            whole(PatchId::SkillSounds, "audio sounds"),
            whole(PatchId::MonsterSounds, "audio sounds"),
        ],
    },
];

/// Saved before groups had keys, when the sidebar listed patches by game system.
pub fn group_for_old_category(index: usize) -> usize {
    let key = match index {
        0 => "map-camera",
        3 => "fewer-effects",
        4 => "sound",
        5 => "items-ui",
        _ => "see-clearly",
    };
    group_index(key).unwrap_or(0)
}

pub fn group_index(key: &str) -> Option<usize> {
    GROUPS.iter().position(|group| group.key == key)
}

pub fn all_settings() -> impl Iterator<Item = &'static Setting> {
    GROUPS.iter().flat_map(|group| group.settings)
}

/// The first row of a patch. Only Lighting has two.
pub fn setting_for(patch: PatchId) -> &'static Setting {
    all_settings()
        .find(|setting| setting.patch == patch)
        .expect("every patch has a row")
}

impl Setting {
    pub fn title(&self) -> &'static str {
        match self.part {
            Part::Whole => patch_info(self.patch).title,
            Part::Options { title, .. } => title,
        }
    }

    pub fn hover(&self) -> &'static str {
        match self.part {
            Part::Whole => patch_info(self.patch).description,
            Part::Options { hover, .. } => hover,
        }
    }

    pub fn owns(&self, key: &str) -> bool {
        self.part.owns(key)
    }

    /// The options drawn under the row. A row that owns one option is that option.
    pub fn sub_options(&self) -> impl Iterator<Item = &'static PatchOption> + use<> {
        let part = self.part;
        let single = matches!(part, Part::Options { keys, .. } if keys.len() == 1);
        patch_options(self.patch)
            .iter()
            .filter(move |option| !single && part.owns(option.key))
    }

    fn owned_parts(&self) -> impl Iterator<Item = &'static PatchOption> {
        patch_options(self.patch)
            .iter()
            .filter(|option| !option.extra && self.owns(option.key))
    }

    pub fn is_on(&self, selected: &HashSet<PatchId>, options: &PatchOptions) -> bool {
        if !selected.contains(&self.patch) {
            return false;
        }
        match self.part {
            Part::Whole => true,
            Part::Options { keys, .. } => keys.iter().any(|key| options.enabled(self.patch, key)),
        }
    }

    /// Mute all effect sounds already covers the narrower sound rows.
    pub fn is_included(&self, selected: &HashSet<PatchId>) -> bool {
        matches!(self.patch, PatchId::SkillSounds | PatchId::MonsterSounds)
            && selected.contains(&PatchId::DisableSounds)
    }

    pub fn set_on(&self, on: bool, selected: &mut HashSet<PatchId>, options: &mut PatchOptions) {
        let patch = self.patch;
        if on {
            if let Part::Options { .. } = self.part
                && !selected.contains(&patch)
            {
                for option in patch_options(patch) {
                    if !option.extra && !self.owns(option.key) {
                        options.set(patch, option.key, false);
                    }
                }
            }
            // A row turned back on from nothing checked gets its defaults, or every part when
            // no part is on by default.
            if !self
                .owned_parts()
                .any(|option| options.enabled(patch, option.key))
            {
                let has_default = self.owned_parts().any(|option| option.default);
                for option in self.owned_parts() {
                    options.set(patch, option.key, option.default || !has_default);
                }
            }
            selected.insert(patch);
        } else {
            let other_rows_on = selected.contains(&patch)
                && patch_options(patch).iter().any(|option| {
                    !option.extra && !self.owns(option.key) && options.enabled(patch, option.key)
                });
            // Options are kept when the whole patch goes off, so turning it back on restores them.
            if other_rows_on {
                for option in self.owned_parts() {
                    options.set(patch, option.key, false);
                }
            } else {
                selected.remove(&patch);
            }
        }
    }

    /// Unchecking the last option turns the row off, so a selected patch always does something.
    pub fn set_option(
        &self,
        key: &str,
        enabled: bool,
        selected: &mut HashSet<PatchId>,
        options: &mut PatchOptions,
    ) {
        options.set(self.patch, key, enabled);
        let has_parts = self.owned_parts().next().is_some();
        if has_parts
            && !self
                .owned_parts()
                .any(|option| options.enabled(self.patch, option.key))
        {
            self.set_on(false, selected, options);
        }
    }

    pub fn matches_search(&self, query: &str) -> bool {
        query.split_whitespace().all(|term| {
            contains_ignore_case(self.title(), term)
                || contains_ignore_case(self.hover(), term)
                || contains_ignore_case(self.aliases, term)
                || self
                    .sub_options()
                    .any(|option| contains_ignore_case(option.label, term))
        })
    }
}

fn contains_ignore_case(haystack: &str, needle: &str) -> bool {
    let needle = needle.as_bytes();
    needle.is_empty()
        || haystack
            .as_bytes()
            .windows(needle.len())
            .any(|window| window.eq_ignore_ascii_case(needle))
}

/// The rows of a group that are on, leaving out rows another selected row already covers.
pub fn group_on_settings<'a>(
    group: &'a Group,
    selected: &'a HashSet<PatchId>,
    options: &'a PatchOptions,
) -> impl Iterator<Item = &'a Setting> {
    group
        .settings
        .iter()
        .filter(|setting| setting.is_on(selected, options) && !setting.is_included(selected))
}

pub fn group_on_count(group: &Group, selected: &HashSet<PatchId>, options: &PatchOptions) -> usize {
    group_on_settings(group, selected, options).count()
}

/// What a preset switch changed, for the banner, its markers, and Undo.
#[derive(Default)]
pub struct Changes {
    pub rows_on: Vec<(usize, usize)>,
    pub options_on: Vec<(PatchId, &'static str)>,
    pub turned_on: usize,
    pub turned_off: usize,
}

pub fn diff(
    before: (&HashSet<PatchId>, &PatchOptions),
    after: (&HashSet<PatchId>, &PatchOptions),
) -> Changes {
    let mut changes = Changes::default();
    for (group_index, group) in GROUPS.iter().enumerate() {
        for (row_index, setting) in group.settings.iter().enumerate() {
            // Mute all effect sounds already counts for the rows it includes.
            if setting.is_included(before.0) || setting.is_included(after.0) {
                continue;
            }
            let was_on = setting.is_on(before.0, before.1);
            let is_on = setting.is_on(after.0, after.1);
            if !was_on && is_on {
                changes.rows_on.push((group_index, row_index));
                changes.turned_on += 1;
            } else if was_on && !is_on {
                changes.turned_off += 1;
            } else if was_on {
                for option in setting.sub_options() {
                    let old = before.1.enabled(setting.patch, option.key);
                    let new = after.1.enabled(setting.patch, option.key);
                    if !old && new {
                        changes.options_on.push((setting.patch, option.key));
                        changes.turned_on += 1;
                    } else if old && !new {
                        changes.turned_off += 1;
                    }
                }
            }
        }
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_poe2smoother::patches::{all_patches, all_profiles};

    fn setting(title: &str) -> &'static Setting {
        all_settings()
            .find(|setting| setting.title() == title)
            .unwrap()
    }

    #[test]
    fn every_patch_option_belongs_to_exactly_one_row() {
        for info in all_patches() {
            let rows: Vec<_> = all_settings()
                .filter(|setting| setting.patch == info.id)
                .collect();
            assert!(!rows.is_empty(), "{} has no row", info.name);
            for option in patch_options(info.id) {
                let owners = rows.iter().filter(|row| row.owns(option.key)).count();
                assert_eq!(owners, 1, "{}.{}", info.name, option.key);
            }
        }
    }

    #[test]
    fn rows_only_list_the_options_they_own() {
        let lighting: Vec<_> = all_settings()
            .filter(|setting| setting.patch == PatchId::Light)
            .map(|setting| {
                setting
                    .sub_options()
                    .map(|option| option.key)
                    .collect::<Vec<_>>()
            })
            .collect();
        assert_eq!(
            lighting,
            [
                vec![],
                vec!["player_light", "environment_mapping", "global_illumination"]
            ]
        );
    }

    #[test]
    fn group_keys_are_unique() {
        let keys: HashSet<_> = GROUPS.iter().map(|group| group.key).collect();
        assert_eq!(keys.len(), GROUPS.len());
    }

    #[test]
    fn old_category_indexes_open_the_matching_group() {
        let titles: Vec<_> = (0..6)
            .map(|index| GROUPS[group_for_old_category(index)].title)
            .collect();
        assert_eq!(
            titles,
            [
                "Map and camera",
                "See clearly",
                "See clearly",
                "Fewer effects",
                "Sound",
                "Items and UI",
            ]
        );
    }

    #[test]
    fn turning_on_one_lighting_row_leaves_the_other_off() {
        let mut selected = HashSet::new();
        let mut options = PatchOptions::new();
        let brighten = setting("Brighten dark areas");
        let extras = setting("Remove lighting extras");

        brighten.set_on(true, &mut selected, &mut options);
        assert!(brighten.is_on(&selected, &options));
        assert!(!extras.is_on(&selected, &options));
        assert!(options.any_enabled(PatchId::Light));

        extras.set_on(true, &mut selected, &mut options);
        assert!(extras.is_on(&selected, &options));
        for option in patch_options(PatchId::Light) {
            assert!(options.enabled(PatchId::Light, option.key));
        }

        brighten.set_on(false, &mut selected, &mut options);
        assert!(selected.contains(&PatchId::Light));
        assert!(!brighten.is_on(&selected, &options));
        extras.set_on(false, &mut selected, &mut options);
        assert!(!selected.contains(&PatchId::Light));
    }

    #[test]
    fn lighting_extras_remember_unchecked_options() {
        let mut selected = HashSet::new();
        let mut options = PatchOptions::new();
        let brighten = setting("Brighten dark areas");
        let extras = setting("Remove lighting extras");

        extras.set_on(true, &mut selected, &mut options);
        extras.set_option("player_light", false, &mut selected, &mut options);
        extras.set_on(false, &mut selected, &mut options);
        assert!(!selected.contains(&PatchId::Light));
        extras.set_on(true, &mut selected, &mut options);
        assert!(!options.enabled(PatchId::Light, "player_light"));
        assert!(options.enabled(PatchId::Light, "global_illumination"));
        assert!(!brighten.is_on(&selected, &options));
    }

    #[test]
    fn preset_diff_skips_rows_mute_all_includes() {
        let before = HashSet::from([PatchId::SkillSounds]);
        let after = HashSet::from([PatchId::DisableSounds]);
        let options = PatchOptions::new();
        let changes = diff((&before, &options), (&after, &options));
        assert_eq!((changes.turned_on, changes.turned_off), (1, 0));
    }

    #[test]
    fn unchecking_the_last_option_turns_the_row_off() {
        let mut selected = HashSet::new();
        let mut options = PatchOptions::new();
        let filters = setting("Remove screen filters");
        filters.set_on(true, &mut selected, &mut options);
        for option in patch_options(PatchId::PostProcess) {
            filters.set_option(option.key, false, &mut selected, &mut options);
        }
        assert!(!selected.contains(&PatchId::PostProcess));

        filters.set_on(true, &mut selected, &mut options);
        assert!(options.any_enabled(PatchId::PostProcess));
        for option in patch_options(PatchId::PostProcess) {
            assert!(options.enabled(PatchId::PostProcess, option.key));
        }
    }

    #[test]
    fn turning_monster_icons_back_on_restores_its_default_rarities() {
        let mut selected = HashSet::new();
        let mut options = PatchOptions::new();
        let icons = setting("Mark monsters on the minimap");
        icons.set_on(true, &mut selected, &mut options);
        icons.set_option("rare", false, &mut selected, &mut options);
        icons.set_option("unique", false, &mut selected, &mut options);
        assert!(!selected.contains(&PatchId::MonsterIcons));

        icons.set_on(true, &mut selected, &mut options);
        let on: Vec<&str> = patch_options(PatchId::MonsterIcons)
            .iter()
            .filter(|option| options.enabled(PatchId::MonsterIcons, option.key))
            .map(|option| option.key)
            .collect();
        assert_eq!(on, ["rare", "unique"]);
    }

    #[test]
    fn extra_options_never_turn_a_row_off() {
        let mut selected = HashSet::new();
        let mut options = PatchOptions::new();
        let mtx = setting("Remove MTX effects");
        mtx.set_on(true, &mut selected, &mut options);
        mtx.set_option("town_portals", true, &mut selected, &mut options);
        mtx.set_option("town_portals", false, &mut selected, &mut options);
        assert!(mtx.is_on(&selected, &options));

        let loading = setting("Hide loading screen art");
        loading.set_on(true, &mut selected, &mut options);
        for key in ["tip", "area_name", "gears"] {
            loading.set_option(key, true, &mut selected, &mut options);
        }
        for key in ["tip", "area_name", "gears"] {
            loading.set_option(key, false, &mut selected, &mut options);
        }
        assert!(loading.is_on(&selected, &options));
    }

    #[test]
    fn mute_all_includes_the_narrower_sound_rows() {
        let mut selected = HashSet::from([PatchId::DisableSounds, PatchId::SkillSounds]);
        let options = PatchOptions::new();
        let sound = &GROUPS[group_index("sound").unwrap()];
        assert!(setting("Mute skill sounds").is_included(&selected));
        assert_eq!(group_on_count(sound, &selected, &options), 1);
        selected.remove(&PatchId::DisableSounds);
        assert_eq!(group_on_count(sound, &selected, &options), 1);
    }

    #[test]
    fn clarity_to_balanced_turns_on_eight_settings() {
        let clarity = &all_profiles()[0];
        let balanced = &all_profiles()[1];
        let before: HashSet<_> = clarity.patches.iter().copied().collect();
        let after: HashSet<_> = balanced.patches.iter().copied().collect();
        let changes = diff((&before, &clarity.options()), (&after, &balanced.options()));
        assert_eq!(changes.turned_on, 8);
        assert_eq!(changes.turned_off, 0);
        assert_eq!(changes.rows_on.len(), 5);
        assert!(
            changes
                .options_on
                .contains(&(PatchId::PostProcess, "bloom"))
        );
    }

    #[test]
    fn search_matches_titles_old_names_and_option_labels() {
        let hits = |query: &str| {
            all_settings()
                .filter(|setting| setting.matches_search(query))
                .map(Setting::title)
                .collect::<Vec<_>>()
        };
        assert_eq!(hits("BLOOM"), ["Remove screen filters"]);
        assert_eq!(hits("atmosphere"), ["Remove fog and weather"]);
        assert!(hits("glow").contains(&"Remove lighting extras"));
        assert!(hits("mtx portals").contains(&"Remove MTX effects"));
        assert_eq!(hits("loading"), ["Hide loading screen art"]);
        assert_eq!(hits("black screen"), ["Hide the world"]);
        assert_eq!(hits("corpse"), ["Remove corpses"]);
        assert!(hits("supply").contains(&"Mark objects on the minimap"));
        assert!(hits("vaal temple").contains(&"Mark objects on the minimap"));
        assert!(hits("boss room").contains(&"Mark objects on the minimap"));
        assert!(hits("secret room").contains(&"Mark objects on the minimap"));
        assert!(hits("nothing like this").is_empty());
    }
}
