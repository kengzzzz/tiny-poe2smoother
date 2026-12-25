use super::atlas_nodes::AtlasHighlight;
use super::color_mods::{ColorModEntry, default_color_mods};
use super::effect_skills::EffectSkillOverride;
use super::minimap::MinimapStyle;
use super::monster_effects::MonsterEffectOverride;
use super::monster_icons::MonsterIconStyle;
use super::object_icons::ObjectIconStyle;
use crate::bundle::BundleFile;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PatchId {
    Camera,
    Minimap,
    AtlasFog,
    Atmosphere,
    Shadow,
    Light,
    PostProcess,
    BlackScreen,
    Effects,
    Particles,
    Delirium,
    Corpses,
    MtxSoft,
    DisableSounds,
    SkillSounds,
    MonsterSounds,
    ColorMods,
    CompactModLines,
    MonsterHpBar,
    MonsterIcons,
    ObjectIcons,
    AtlasNodes,
    LoadingScreen,
}

#[derive(Debug, Clone)]
pub struct PatchInfo {
    pub id: PatchId,
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct PatchOption {
    pub key: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub default: bool,
    /// Widens the patch, so it doesn't count as a required part.
    pub extra: bool,
}

#[derive(Debug, Clone)]
pub struct ProfileInfo {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub patches: &'static [PatchId],
    pub disabled_options: &'static [(PatchId, &'static str)],
}

#[derive(Debug, Clone)]
pub struct PatchChange {
    pub path: String,
    pub bundle_name: String,
    pub old_size: usize,
    pub new_size: usize,
}

#[derive(Debug, Clone)]
pub struct PatchSet {
    pub changes: Vec<PatchChange>,
    pub replacements: HashMap<String, Vec<(BundleFile, Vec<u8>)>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PatchOptions(BTreeMap<String, bool>);

impl PatchOptions {
    pub const fn new() -> Self {
        Self(BTreeMap::new())
    }

    /// Matches `option_id` without building it, as the GUI asks once per checkbox per frame.
    pub fn enabled(&self, patch: PatchId, key: &str) -> bool {
        let label = patch_label(patch);
        self.0
            .iter()
            .find(|(id, _)| {
                id.strip_prefix(label)
                    .and_then(|rest| rest.strip_prefix('.'))
                    == Some(key)
            })
            .map_or_else(|| option_default(patch, key), |(_, &enabled)| enabled)
    }

    pub fn set(&mut self, patch: PatchId, key: &str, enabled: bool) {
        let id = option_id(patch, key);
        if enabled == option_default(patch, key) {
            self.0.remove(&id);
        } else {
            self.0.insert(id, enabled);
        }
    }

    pub fn any_enabled(&self, patch: PatchId) -> bool {
        let mut parts = patch_options(patch)
            .iter()
            .filter(|option| !option.extra)
            .peekable();
        parts.peek().is_none() || parts.any(|option| self.enabled(patch, option.key))
    }
}

fn option_id(patch: PatchId, key: &str) -> String {
    format!("{}.{key}", patch_label(patch))
}

fn option_default(patch: PatchId, key: &str) -> bool {
    patch_options(patch)
        .iter()
        .find(|option| option.key == key)
        .is_some_and(|option| option.default)
}

#[derive(Debug, Clone)]
pub struct PatchParams {
    pub zoom: f64,
    pub minimap: MinimapStyle,
    pub monster_icons: MonsterIconStyle,
    pub object_icons: ObjectIconStyle,
    pub atlas: AtlasHighlight,
    pub options: PatchOptions,
    pub color_mods: Vec<ColorModEntry>,
    /// Full scopes from the Skills and Others tabs, which also protect their particles.
    /// The name stays for saved preferences.
    pub effect_skills: Vec<EffectSkillOverride>,
    pub monster_effects: Vec<MonsterEffectOverride>,
    pub kept_mtx: Vec<String>,
}

impl Default for PatchParams {
    fn default() -> Self {
        Self {
            zoom: 2.4,
            minimap: MinimapStyle::default(),
            monster_icons: MonsterIconStyle::default(),
            object_icons: ObjectIconStyle::default(),
            atlas: AtlasHighlight::default(),
            options: PatchOptions::default(),
            color_mods: default_color_mods(),
            effect_skills: Vec::new(),
            monster_effects: Vec::new(),
            kept_mtx: Vec::new(),
        }
    }
}

pub fn all_patches() -> &'static [PatchInfo] {
    &[
        PatchInfo {
            id: PatchId::Camera,
            name: "camera",
            title: "Zoom out farther",
            description: "The camera starts farther out, and the game no longer zooms or moves it by itself.",
        },
        PatchInfo {
            id: PatchId::Minimap,
            name: "minimap",
            title: "Reveal the minimap",
            description: "See the layout of an area before you explore it, in the colors you pick.",
        },
        PatchInfo {
            id: PatchId::AtlasFog,
            name: "atlas-fog",
            title: "Remove Atlas fog",
            description: "Clear the fog that covers the Atlas.",
        },
        PatchInfo {
            id: PatchId::Atmosphere,
            name: "atmosphere",
            title: "Remove fog and weather",
            description: "Remove fog, rain, clouds and the particles that drift through an area.",
        },
        PatchInfo {
            id: PatchId::Shadow,
            name: "shadow",
            title: "Remove shadows",
            description: "Nothing in the game casts a shadow.",
        },
        PatchInfo {
            id: PatchId::Light,
            name: "light",
            title: "Lighting",
            description: "Brighten dark areas and turn off selected lighting systems.",
        },
        PatchInfo {
            id: PatchId::PostProcess,
            name: "post-process",
            title: "Remove screen filters",
            description: "Turn off full-screen filters drawn over the game.",
        },
        PatchInfo {
            id: PatchId::BlackScreen,
            name: "black-screen",
            title: "Hide the world",
            description: "Stop drawing the world. UI, item labels, health bars, and the minimap stay.",
        },
        PatchInfo {
            id: PatchId::Effects,
            name: "effects",
            title: "Reduce skill and monster effects",
            description: "Tone down skill and monster effects. You can pick the ones to keep.",
        },
        PatchInfo {
            id: PatchId::Particles,
            name: "particles",
            title: "Remove all particles",
            description: "Remove every particle effect, including your own skills.",
        },
        PatchInfo {
            id: PatchId::Delirium,
            name: "delirium",
            title: "Remove Delirium fog",
            description: "Remove the Delirium fog and the objects that come with it.",
        },
        PatchInfo {
            id: PatchId::Corpses,
            name: "corpses",
            title: "Remove corpses",
            description: "Monster bodies vanish when they die. Unique monsters and minions keep their bodies. Leave it off if you aim corpse skills.",
        },
        PatchInfo {
            id: PatchId::MtxSoft,
            name: "mtx-soft",
            title: "Remove MTX effects",
            description: "Remove the effects of bought cosmetics and of some unique items. You can pick the ones to keep.",
        },
        PatchInfo {
            id: PatchId::DisableSounds,
            name: "disable-sounds",
            title: "Mute all effect sounds",
            description: "No skill, monster or environment sounds. Music and voices stay.",
        },
        PatchInfo {
            id: PatchId::SkillSounds,
            name: "skill-sounds",
            title: "Mute skill sounds",
            description: "No skill sounds. Everything else stays.",
        },
        PatchInfo {
            id: PatchId::MonsterSounds,
            name: "monster-sounds",
            title: "Mute monster sounds",
            description: "No monster sounds. Everything else stays.",
        },
        PatchInfo {
            id: PatchId::ColorMods,
            name: "color-mods",
            title: "Color mod text",
            description: "Show the mods you pick in color on waystones, items and tablets.",
        },
        PatchInfo {
            id: PatchId::CompactModLines,
            name: "compact-mod-lines",
            title: "Shorter mod lines",
            description: "Shorten the small affix and tier text that Alt shows on items. English client only.",
        },
        PatchInfo {
            id: PatchId::MonsterHpBar,
            name: "monster-hp-bar",
            title: "Always show monster health bars",
            description: "Every monster has a health bar over it, all the time.",
        },
        PatchInfo {
            id: PatchId::MonsterIcons,
            name: "monster-icons",
            title: "Mark monsters on the minimap",
            description: "Monsters get an icon once you are near them.",
        },
        PatchInfo {
            id: PatchId::ObjectIcons,
            name: "object-icons",
            title: "Mark objects on the minimap",
            description: "Some show across the whole map, the others once you get close.",
        },
        PatchInfo {
            id: PatchId::AtlasNodes,
            name: "atlas-nodes",
            title: "Highlight Atlas nodes",
            description: "Fill the Atlas nodes you pick with a bright color.",
        },
        PatchInfo {
            id: PatchId::LoadingScreen,
            name: "loading-screen",
            title: "Hide loading screen art",
            description: "Hide the area picture on loading screens. Loading is not faster.",
        },
    ]
}

const fn on(key: &'static str, label: &'static str, description: &'static str) -> PatchOption {
    PatchOption {
        key,
        label,
        description,
        default: true,
        extra: false,
    }
}

const ATMOSPHERE_OPTIONS: &[PatchOption] = &[
    on("fog", "Fog", "Fog that gets thicker in the distance."),
    on(
        "screenspace_fog",
        "Screen fog",
        "Fog that drifts right in front of the camera.",
    ),
    on("rain", "Rain", "Falling rain and its splashes."),
    on("clouds", "Clouds", "Cloud cover moving overhead."),
    on(
        "area",
        "Ground particles",
        "Ground detail and weather that follows the player.",
    ),
    on(
        "effect_spawner",
        "Embers and souls",
        "Embers, souls and other effects that keep appearing in an area.",
    ),
];

const LIGHT_OPTIONS: &[PatchOption] = &[
    on(
        "directional_light",
        "Brighten dark areas",
        "Uses the game's default sun in every area, which lights up dark places.",
    ),
    on(
        "player_light",
        "Player glow",
        "The glow that follows your character.",
    ),
    on(
        "environment_mapping",
        "Reflections",
        "Reflections and the light from the sky.",
    ),
    on(
        "global_illumination",
        "Bounced light",
        "Light that bounces off surfaces, and soft shadows in corners.",
    ),
];

const POST_PROCESS_OPTIONS: &[PatchOption] = &[
    on("vignette", "Dark edges", "Darkened screen edges."),
    on("depth_of_field", "Blur", "Background and foreground blur."),
    on(
        "desaturation",
        "Grey screen",
        "The screen washing out when chilled or on low life.",
    ),
    on("bloom", "Glow", "The glow around bright things."),
];

const COMPACT_MOD_LINES_OPTIONS: &[PatchOption] = &[
    on(
        "affix",
        "Prefix as P",
        "\"Prefix Modifier\" becomes \"P\", \"Suffix Modifier\" becomes \"S\".",
    ),
    on(
        "tier",
        "Tier as T2 L45",
        "\"(Tier: 2, Lvl: 45)\" becomes \"T2 L45\".",
    ),
];

const MONSTER_ICON_OPTIONS: &[PatchOption] = &[
    PatchOption {
        key: "normal",
        label: "Normal",
        description: "White-named monsters.",
        default: false,
        extra: false,
    },
    PatchOption {
        key: "magic",
        label: "Magic",
        description: "Blue-named monsters.",
        default: false,
        extra: false,
    },
    on("rare", "Rare", "Yellow-named monsters."),
    on("unique", "Unique", "Orange-named monsters."),
];

const OBJECT_ICON_OPTIONS: &[PatchOption] = &[
    on(
        "checkpoints",
        "Checkpoints",
        "Stay marked after you use them.",
    ),
    on(
        "waypoints",
        "Waypoints",
        "Stay marked after you unlock them.",
    ),
    on("exits", "Exits", "Ways to other areas, doors and portals."),
    on("essences", "Essences", "Until you open them."),
    on("strongboxes", "Strongboxes", "Until you open them."),
    on("shrines", "Shrines", "Until you use them."),
    on("breaches", "Breaches", "Until you open them."),
    on("abyss", "Abyss", "Cracks and pits, until they close."),
    on("expedition", "Expedition", "Remnants, until they are used."),
    on(
        "delirium",
        "Delirium",
        "Shards in the fog, until they burst.",
    ),
    on("ritual", "Ritual", "Altars, until you finish the ritual."),
    on("supplies", "Supply chests", "Until you open them."),
    on(
        "vaal_beacons",
        "Vaal beacons",
        "For Atziri's Temple, until you energise them.",
    ),
    on(
        "boss_rooms",
        "Boss rooms",
        "Until the boss dies. In maps, the boss checkpoint stays marked.",
    ),
    PatchOption {
        key: "landmarks",
        label: "Landmarks",
        description: "And secret rooms, until you find them.",
        default: false,
        extra: false,
    },
    on("quest", "Quest objects", "While your quest needs them."),
];

const MTX_OPTIONS: &[PatchOption] = &[PatchOption {
    key: "town_portals",
    label: "Town portals",
    description: "Also remove town portal effects. Leave it off to keep portals visible.",
    default: false,
    extra: true,
}];

const LOADING_SCREEN_OPTIONS: &[PatchOption] = &[
    PatchOption {
        key: "tip",
        label: "Tip",
        description: "Also hide the gameplay tip.",
        default: false,
        extra: true,
    },
    PatchOption {
        key: "area_name",
        label: "Area name",
        description: "Also hide the area name.",
        default: false,
        extra: true,
    },
    PatchOption {
        key: "gears",
        label: "Gears",
        description: "Also hide the spinning gears. With all three checked, the screen stays fully black while loading.",
        default: false,
        extra: true,
    },
];

pub fn patch_options(id: PatchId) -> &'static [PatchOption] {
    match id {
        PatchId::Atmosphere => ATMOSPHERE_OPTIONS,
        PatchId::Light => LIGHT_OPTIONS,
        PatchId::PostProcess => POST_PROCESS_OPTIONS,
        PatchId::CompactModLines => COMPACT_MOD_LINES_OPTIONS,
        PatchId::MtxSoft => MTX_OPTIONS,
        PatchId::MonsterIcons => MONSTER_ICON_OPTIONS,
        PatchId::ObjectIcons => OBJECT_ICON_OPTIONS,
        PatchId::LoadingScreen => LOADING_SCREEN_OPTIONS,
        _ => &[],
    }
}

pub fn all_profiles() -> &'static [ProfileInfo] {
    const CLARITY: &[PatchId] = &[
        PatchId::Minimap,
        PatchId::AtlasFog,
        PatchId::MonsterHpBar,
        PatchId::Atmosphere,
        PatchId::PostProcess,
    ];
    const BALANCED: &[PatchId] = &[
        PatchId::Minimap,
        PatchId::AtlasFog,
        PatchId::MonsterHpBar,
        PatchId::Atmosphere,
        PatchId::PostProcess,
        PatchId::Delirium,
        PatchId::Effects,
        PatchId::MtxSoft,
        PatchId::MonsterIcons,
        PatchId::ObjectIcons,
    ];
    const PERFORMANCE: &[PatchId] = &[
        PatchId::Minimap,
        PatchId::AtlasFog,
        PatchId::MonsterHpBar,
        PatchId::Atmosphere,
        PatchId::PostProcess,
        PatchId::Delirium,
        PatchId::Effects,
        PatchId::MtxSoft,
        PatchId::MonsterIcons,
        PatchId::ObjectIcons,
        PatchId::Particles,
        PatchId::Shadow,
        PatchId::Light,
    ];
    &[
        ProfileInfo {
            name: "clarity",
            title: "Clarity",
            description: "Revealed maps and clear sightlines. Skill effects stay untouched.",
            patches: CLARITY,
            disabled_options: &[
                (PatchId::Atmosphere, "area"),
                (PatchId::Atmosphere, "effect_spawner"),
                (PatchId::PostProcess, "bloom"),
            ],
        },
        ProfileInfo {
            name: "balanced",
            title: "Balanced",
            description: "Clarity, plus monsters and objects on the minimap, and fewer skill, Delirium and MTX effects.",
            patches: BALANCED,
            disabled_options: &[],
        },
        ProfileInfo {
            name: "performance",
            title: "Performance",
            description: "Balanced, without particles, shadows and extra lighting.",
            patches: PERFORMANCE,
            disabled_options: &[],
        },
    ]
}

impl ProfileInfo {
    pub fn options(&self) -> PatchOptions {
        let mut options = PatchOptions::new();
        for (patch, key) in self.disabled_options {
            options.set(*patch, key, false);
        }
        options
    }

    pub fn matches(&self, selected: &HashSet<PatchId>, options: &PatchOptions) -> bool {
        if selected.len() != self.patches.len()
            || !self.patches.iter().all(|patch| selected.contains(patch))
        {
            return false;
        }
        let expected = self.options();
        self.patches.iter().all(|&patch| {
            patch_options(patch).iter().all(|option| {
                options.enabled(patch, option.key) == expected.enabled(patch, option.key)
            })
        })
    }
}

pub fn parse_patch(name: &str) -> Option<PatchId> {
    if name.eq_ignore_ascii_case("zero-particles") {
        return Some(PatchId::Particles);
    }
    all_patches()
        .iter()
        .find(|patch| patch.name.eq_ignore_ascii_case(name))
        .map(|patch| patch.id)
}

/// Settings saved before version 1 kept Bloom under Atmosphere.
pub const SAVED_SETTINGS_VERSION: u32 = 1;

/// Also migrates the removed fog, rain, clouds, and env-particles patches, and the moved Bloom option.
pub fn parse_saved_patches(
    names: &[String],
    options: &mut PatchOptions,
    version: u32,
) -> HashSet<PatchId> {
    let saved_bloom = options.0.remove("atmosphere.bloom");
    if let Some(enabled) = saved_bloom {
        options.set(PatchId::PostProcess, "bloom", enabled);
    }
    let mut selected = HashSet::new();
    let mut legacy_layers = BTreeSet::new();
    let mut legacy_all_layers = false;
    for name in names {
        match name.to_ascii_lowercase().as_str() {
            "env-particles" => legacy_all_layers = true,
            layer @ ("fog" | "rain" | "clouds") => {
                legacy_layers.insert(layer.to_string());
            }
            other => selected.extend(parse_patch(other)),
        }
    }
    let removed_bloom =
        legacy_all_layers || (selected.contains(&PatchId::Atmosphere) && saved_bloom.is_none());
    if legacy_all_layers || !legacy_layers.is_empty() {
        selected.insert(PatchId::Atmosphere);
        for option in patch_options(PatchId::Atmosphere) {
            let enabled = legacy_all_layers || legacy_layers.contains(option.key);
            options.set(PatchId::Atmosphere, option.key, enabled);
        }
    }
    // Older settings keep the bloom they had, without turning on other screen filters.
    if version < 1 {
        if removed_bloom && !selected.contains(&PatchId::PostProcess) {
            selected.insert(PatchId::PostProcess);
            for option in patch_options(PatchId::PostProcess) {
                options.set(PatchId::PostProcess, option.key, option.key == "bloom");
            }
        }
        if selected.contains(&PatchId::PostProcess) {
            options.set(PatchId::PostProcess, "bloom", removed_bloom);
            // Bloom stays on when it is the only filter left, so the selection can still apply.
            if !options.any_enabled(PatchId::PostProcess) {
                options.set(PatchId::PostProcess, "bloom", true);
            }
        }
        if removed_bloom && !options.any_enabled(PatchId::Atmosphere) {
            selected.remove(&PatchId::Atmosphere);
        }
    }
    selected
}

pub fn patch_info(id: PatchId) -> &'static PatchInfo {
    all_patches()
        .iter()
        .find(|patch| patch.id == id)
        .expect("every PatchId has a PatchInfo")
}

pub(super) fn patch_label(id: PatchId) -> &'static str {
    patch_info(id).name
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn every_patch_id_has_info_and_unique_name() {
        let names: HashSet<_> = all_patches().iter().map(|patch| patch.name).collect();
        assert_eq!(names.len(), all_patches().len());
        for profile in all_profiles() {
            for patch in profile.patches {
                patch_info(*patch);
            }
        }
    }

    #[test]
    fn options_store_only_non_default_values() {
        let mut options = PatchOptions::new();
        options.set(PatchId::Atmosphere, "fog", true);
        options.set(PatchId::MtxSoft, "town_portals", false);
        assert_eq!(options, PatchOptions::new());

        options.set(PatchId::Atmosphere, "area", false);
        assert!(!options.enabled(PatchId::Atmosphere, "area"));
        assert!(options.enabled(PatchId::Atmosphere, "fog"));
        assert!(!options.enabled(PatchId::MtxSoft, "town_portals"));

        options.set(PatchId::Atmosphere, "area", true);
        assert_eq!(options, PatchOptions::new());
    }

    #[test]
    fn saved_option_keys_still_load() {
        let saved = PatchOptions(BTreeMap::from([
            ("atmosphere.fog".to_string(), false),
            ("loading-screen.tip".to_string(), true),
            ("object-icons.supplies".to_string(), false),
            ("light.player_light_x".to_string(), false),
            ("lightx.player_light".to_string(), false),
            ("light".to_string(), false),
            ("atmosphere.bloom".to_string(), false),
        ]));
        assert!(!saved.enabled(PatchId::Atmosphere, "fog"));
        assert!(saved.enabled(PatchId::Atmosphere, "rain"));
        assert!(saved.enabled(PatchId::LoadingScreen, "tip"));
        assert!(!saved.enabled(PatchId::LoadingScreen, "area_name"));
        assert!(!saved.enabled(PatchId::ObjectIcons, "supplies"));
        assert!(saved.enabled(PatchId::Light, "player_light"));
        assert!(saved.enabled(PatchId::PostProcess, "bloom"));

        let mut options = PatchOptions::new();
        options.set(PatchId::LoadingScreen, "tip", true);
        options.set(PatchId::ObjectIcons, "supplies", false);
        options.set(PatchId::Atmosphere, "fog", false);
        let keys: Vec<&str> = options.0.keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            [
                "atmosphere.fog",
                "loading-screen.tip",
                "object-icons.supplies"
            ]
        );
    }

    #[test]
    fn any_enabled_is_false_only_when_every_option_is_off() {
        let mut options = PatchOptions::new();
        assert!(options.any_enabled(PatchId::Camera));
        for option in patch_options(PatchId::PostProcess) {
            options.set(PatchId::PostProcess, option.key, false);
        }
        assert!(!options.any_enabled(PatchId::PostProcess));
        assert!(options.any_enabled(PatchId::Light));
        assert!(options.any_enabled(PatchId::MtxSoft));
    }

    #[test]
    fn no_preset_removes_corpses() {
        assert!(patch_options(PatchId::Corpses).is_empty());
        assert!(
            all_profiles()
                .iter()
                .all(|profile| !profile.patches.contains(&PatchId::Corpses))
        );
    }

    #[test]
    fn loading_screen_switches_are_extras_and_no_preset_includes_it() {
        let switches = patch_options(PatchId::LoadingScreen);
        let keys: Vec<&str> = switches.iter().map(|option| option.key).collect();
        assert_eq!(keys, ["tip", "area_name", "gears"]);
        assert!(
            switches
                .iter()
                .all(|option| option.extra && !option.default)
        );
        assert!(PatchOptions::new().any_enabled(PatchId::LoadingScreen));
        assert!(
            all_profiles()
                .iter()
                .all(|profile| !profile.patches.contains(&PatchId::LoadingScreen))
        );
    }

    #[test]
    fn profile_matches_its_own_selection_and_options_only() {
        let clarity = &all_profiles()[0];
        let selected: HashSet<_> = clarity.patches.iter().copied().collect();
        let options = clarity.options();
        assert!(clarity.matches(&selected, &options));
        assert!(!all_profiles()[1].matches(&selected, &options));

        let mut edited = options.clone();
        edited.set(PatchId::PostProcess, "bloom", true);
        assert!(!clarity.matches(&selected, &edited));

        let mut extra = selected;
        extra.insert(PatchId::Camera);
        assert!(!clarity.matches(&extra, &options));
    }

    #[test]
    fn options_of_unselected_patches_do_not_affect_profile_match() {
        let balanced = &all_profiles()[1];
        let selected: HashSet<_> = balanced.patches.iter().copied().collect();
        let mut options = balanced.options();
        options.set(PatchId::Light, "player_light", false);
        assert!(balanced.matches(&selected, &options));
    }

    #[test]
    fn saved_env_particles_migrates_to_atmosphere_with_every_layer() {
        let mut options = PatchOptions::new();
        let selected = parse_saved_patches(
            &names(&["env-particles", "fog", "minimap", "unknown"]),
            &mut options,
            SAVED_SETTINGS_VERSION,
        );
        assert_eq!(
            selected,
            HashSet::from([PatchId::Atmosphere, PatchId::Minimap])
        );
        for option in patch_options(PatchId::Atmosphere) {
            assert!(options.enabled(PatchId::Atmosphere, option.key));
        }
    }

    #[test]
    fn saved_weather_patches_migrate_to_matching_layers_only() {
        let mut options = PatchOptions::new();
        let selected = parse_saved_patches(&names(&["fog", "rain"]), &mut options, 0);
        assert_eq!(selected, HashSet::from([PatchId::Atmosphere]));
        let enabled: Vec<_> = patch_options(PatchId::Atmosphere)
            .iter()
            .filter(|option| options.enabled(PatchId::Atmosphere, option.key))
            .map(|option| option.key)
            .collect();
        assert_eq!(enabled, ["fog", "rain"]);
    }

    #[test]
    fn saved_bloom_choice_moves_to_screen_filters() {
        let mut options = PatchOptions(BTreeMap::from([
            ("atmosphere.bloom".to_string(), false),
            ("atmosphere.fog".to_string(), false),
        ]));
        let selected =
            parse_saved_patches(&names(&["atmosphere", "post-process"]), &mut options, 0);
        assert_eq!(
            selected,
            HashSet::from([PatchId::Atmosphere, PatchId::PostProcess])
        );
        assert!(!options.enabled(PatchId::PostProcess, "bloom"));
        assert!(!options.enabled(PatchId::Atmosphere, "fog"));
        assert!(!options.0.contains_key("atmosphere.bloom"));
    }

    fn old_bloom_only_atmosphere() -> PatchOptions {
        let mut options = PatchOptions::new();
        for option in patch_options(PatchId::Atmosphere) {
            options.set(PatchId::Atmosphere, option.key, false);
        }
        options
    }

    fn only_bloom_filter(options: &PatchOptions) -> bool {
        patch_options(PatchId::PostProcess).iter().all(|option| {
            options.enabled(PatchId::PostProcess, option.key) == (option.key == "bloom")
        })
    }

    #[test]
    fn old_bloom_only_atmosphere_becomes_bloom_only_screen_filters() {
        let mut options = old_bloom_only_atmosphere();
        let selected = parse_saved_patches(&names(&["atmosphere", "minimap"]), &mut options, 0);
        assert_eq!(
            selected,
            HashSet::from([PatchId::PostProcess, PatchId::Minimap])
        );
        assert!(only_bloom_filter(&options));
    }

    #[test]
    fn old_bloom_only_atmosphere_with_screen_filters_drops_atmosphere() {
        let mut options = old_bloom_only_atmosphere();
        let selected =
            parse_saved_patches(&names(&["atmosphere", "post-process"]), &mut options, 0);
        assert_eq!(selected, HashSet::from([PatchId::PostProcess]));
        for option in patch_options(PatchId::PostProcess) {
            assert!(options.enabled(PatchId::PostProcess, option.key));
        }
    }

    #[test]
    fn old_screen_filters_without_atmosphere_keep_bloom() {
        for list in [&["post-process"][..], &["fog", "post-process"]] {
            let mut options = PatchOptions::new();
            let selected = parse_saved_patches(&names(list), &mut options, 0);
            assert!(selected.contains(&PatchId::PostProcess), "{list:?}");
            assert!(!options.enabled(PatchId::PostProcess, "bloom"), "{list:?}");
            assert!(
                options.enabled(PatchId::PostProcess, "vignette"),
                "{list:?}"
            );
        }
        let mut options = PatchOptions::new();
        parse_saved_patches(
            &names(&["post-process"]),
            &mut options,
            SAVED_SETTINGS_VERSION,
        );
        assert!(options.enabled(PatchId::PostProcess, "bloom"));
    }

    #[test]
    fn save_from_a_downgrade_takes_bloom_from_atmosphere() {
        let mut options = PatchOptions::new();
        options.set(PatchId::PostProcess, "bloom", false);
        let selected =
            parse_saved_patches(&names(&["atmosphere", "post-process"]), &mut options, 0);
        assert_eq!(
            selected,
            HashSet::from([PatchId::Atmosphere, PatchId::PostProcess])
        );
        assert!(options.enabled(PatchId::PostProcess, "bloom"));
    }

    #[test]
    fn old_screen_filters_with_every_filter_off_keep_bloom_on() {
        let mut options = PatchOptions::new();
        for key in ["vignette", "depth_of_field", "desaturation"] {
            options.set(PatchId::PostProcess, key, false);
        }
        let selected = parse_saved_patches(&names(&["post-process"]), &mut options, 0);
        assert_eq!(selected, HashSet::from([PatchId::PostProcess]));
        assert!(only_bloom_filter(&options));
    }

    #[test]
    fn old_atmosphere_with_bloom_adds_bloom_only_screen_filters() {
        for list in [&["atmosphere"][..], &["env-particles"]] {
            let mut options = PatchOptions::new();
            let selected = parse_saved_patches(&names(list), &mut options, 0);
            assert_eq!(
                selected,
                HashSet::from([PatchId::Atmosphere, PatchId::PostProcess]),
                "{list:?}"
            );
            assert!(options.enabled(PatchId::Atmosphere, "fog"));
            assert!(only_bloom_filter(&options));
        }
    }

    #[test]
    fn old_atmosphere_with_bloom_unchecked_does_not_add_screen_filters() {
        let mut options = PatchOptions(BTreeMap::from([("atmosphere.bloom".to_string(), false)]));
        let selected = parse_saved_patches(&names(&["atmosphere"]), &mut options, 0);
        assert_eq!(selected, HashSet::from([PatchId::Atmosphere]));
    }

    #[test]
    fn old_selection_with_screen_filters_keeps_its_filter_options() {
        let mut options = PatchOptions::new();
        options.set(PatchId::PostProcess, "vignette", false);
        let saved = options.clone();
        let selected =
            parse_saved_patches(&names(&["atmosphere", "post-process"]), &mut options, 0);
        assert_eq!(
            selected,
            HashSet::from([PatchId::Atmosphere, PatchId::PostProcess])
        );
        assert_eq!(options, saved);
    }

    #[test]
    fn current_settings_skip_the_bloom_selection_move() {
        let mut options = old_bloom_only_atmosphere();
        let saved = options.clone();
        let selected = parse_saved_patches(
            &names(&["atmosphere"]),
            &mut options,
            SAVED_SETTINGS_VERSION,
        );
        assert_eq!(selected, HashSet::from([PatchId::Atmosphere]));
        assert_eq!(options, saved);
    }

    #[test]
    fn saved_names_keep_current_patches_and_aliases() {
        let mut options = PatchOptions::new();
        let selected = parse_saved_patches(
            &names(&["Camera", "zero-particles", "mtx-soft"]),
            &mut options,
            0,
        );
        assert_eq!(
            selected,
            HashSet::from([PatchId::Camera, PatchId::Particles, PatchId::MtxSoft])
        );
        assert_eq!(options, PatchOptions::new());
    }
}
