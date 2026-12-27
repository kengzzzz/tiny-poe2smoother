use super::catalog::{PatchId, PatchOptions};
use super::datc64::{parse_table, utf16le_string_at};
use super::far_markers::{self, FarMarkers};
use super::monster_icons::{IconColor, IconShape, IconSize, MARKER, MarkerIcon, monster_hook_bit};
use super::targeting::is_template;
use super::text::{decode_utf16, encode_utf16_bom};
use crate::bundle::{BundleFile, BundleIndex, BundleStore};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::ops::Range;

const GUARD: &str = "tps_obj";
const ICON_TABLE_PATH: &str = "data/balance/minimapicons.datc64";
/// Kinds found by the icon a template declares rather than by a fixed path.
const ICON_KINDS: &[(&str, ObjectKind)] = &[
    ("QuestObject", ObjectKind::Quest),
    ("RitualRune", ObjectKind::Ritual),
];
/// Longer than any real template chain, so a broken `extends` loop still ends.
const MAX_CHAIN: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ObjectKind {
    Checkpoints,
    Waypoints,
    Exits,
    Essences,
    Strongboxes,
    Shrines,
    Breaches,
    Abyss,
    Expedition,
    Delirium,
    Ritual,
    Supplies,
    VaalBeacons,
    BossRooms,
    Landmarks,
    Quest,
}

impl ObjectKind {
    pub const ALL: [Self; 16] = [
        Self::Checkpoints,
        Self::Waypoints,
        Self::Exits,
        Self::Essences,
        Self::Strongboxes,
        Self::Shrines,
        Self::Breaches,
        Self::Abyss,
        Self::Expedition,
        Self::Delirium,
        Self::Ritual,
        Self::Supplies,
        Self::VaalBeacons,
        Self::BossRooms,
        Self::Landmarks,
        Self::Quest,
    ];

    /// The patch option that turns this kind on.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Checkpoints => "checkpoints",
            Self::Waypoints => "waypoints",
            Self::Exits => "exits",
            Self::Essences => "essences",
            Self::Strongboxes => "strongboxes",
            Self::Shrines => "shrines",
            Self::Breaches => "breaches",
            Self::Abyss => "abyss",
            Self::Expedition => "expedition",
            Self::Delirium => "delirium",
            Self::Ritual => "ritual",
            Self::Supplies => "supplies",
            Self::VaalBeacons => "vaal_beacons",
            Self::BossRooms => "boss_rooms",
            Self::Landmarks => "landmarks",
            Self::Quest => "quest",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.key() == key)
    }

    pub const fn reach(self) -> ObjectReach {
        match self {
            Self::Checkpoints | Self::Waypoints | Self::Supplies | Self::BossRooms => {
                ObjectReach::WholeMap
            }
            Self::Exits | Self::Breaches | Self::Landmarks => ObjectReach::PartlyWholeMap,
            Self::Essences
            | Self::Strongboxes
            | Self::Shrines
            | Self::Abyss
            | Self::Expedition
            | Self::Delirium
            | Self::Ritual
            | Self::VaalBeacons
            | Self::Quest => ObjectReach::Near,
        }
    }
}

/// How far away the icons of a kind show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectReach {
    Near,
    /// Some of its objects are not part of a room file, so those show once you get close.
    PartlyWholeMap,
    WholeMap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ObjectIconStyle {
    pub checkpoints: MarkerIcon,
    pub waypoints: MarkerIcon,
    pub exits: MarkerIcon,
    pub essences: MarkerIcon,
    pub strongboxes: MarkerIcon,
    pub shrines: MarkerIcon,
    pub breaches: MarkerIcon,
    pub abyss: MarkerIcon,
    pub expedition: MarkerIcon,
    pub delirium: MarkerIcon,
    pub ritual: MarkerIcon,
    pub supplies: MarkerIcon,
    pub vaal_beacons: MarkerIcon,
    pub boss_rooms: MarkerIcon,
    pub landmarks: MarkerIcon,
    pub quest: MarkerIcon,
}

const fn small(color: IconColor, shape: IconShape) -> MarkerIcon {
    MarkerIcon::new(IconSize::Small, color, shape)
}

const fn large(color: IconColor, shape: IconShape) -> MarkerIcon {
    MarkerIcon::new(IconSize::Large, color, shape)
}

impl ObjectIconStyle {
    pub const DEFAULT: Self = Self {
        checkpoints: large(IconColor::Cyan, IconShape::Square),
        waypoints: large(IconColor::Cyan, IconShape::Diamond),
        exits: large(IconColor::Orange, IconShape::Triangle),
        essences: small(IconColor::Purple, IconShape::Hexagon),
        strongboxes: small(IconColor::Yellow, IconShape::Square),
        shrines: small(IconColor::Blue, IconShape::Cross),
        breaches: small(IconColor::Red, IconShape::Moon),
        abyss: small(IconColor::Green, IconShape::Raindrop),
        expedition: small(IconColor::Brown, IconShape::Kite),
        delirium: small(IconColor::White, IconShape::Pentagon),
        ritual: small(IconColor::Red, IconShape::Circle),
        supplies: large(IconColor::Green, IconShape::Square),
        vaal_beacons: small(IconColor::Red, IconShape::Cross),
        // Same look as the game's generic boss room icon.
        boss_rooms: large(IconColor::Red, IconShape::UpsideDownHouse),
        landmarks: small(IconColor::Cyan, IconShape::UpsideDownHouse),
        quest: small(IconColor::Yellow, IconShape::UpsideDownHouse),
    };

    pub const fn get(&self, kind: ObjectKind) -> &MarkerIcon {
        match kind {
            ObjectKind::Checkpoints => &self.checkpoints,
            ObjectKind::Waypoints => &self.waypoints,
            ObjectKind::Exits => &self.exits,
            ObjectKind::Essences => &self.essences,
            ObjectKind::Strongboxes => &self.strongboxes,
            ObjectKind::Shrines => &self.shrines,
            ObjectKind::Breaches => &self.breaches,
            ObjectKind::Abyss => &self.abyss,
            ObjectKind::Expedition => &self.expedition,
            ObjectKind::Delirium => &self.delirium,
            ObjectKind::Ritual => &self.ritual,
            ObjectKind::Supplies => &self.supplies,
            ObjectKind::VaalBeacons => &self.vaal_beacons,
            ObjectKind::BossRooms => &self.boss_rooms,
            ObjectKind::Landmarks => &self.landmarks,
            ObjectKind::Quest => &self.quest,
        }
    }

    pub const fn get_mut(&mut self, kind: ObjectKind) -> &mut MarkerIcon {
        match kind {
            ObjectKind::Checkpoints => &mut self.checkpoints,
            ObjectKind::Waypoints => &mut self.waypoints,
            ObjectKind::Exits => &mut self.exits,
            ObjectKind::Essences => &mut self.essences,
            ObjectKind::Strongboxes => &mut self.strongboxes,
            ObjectKind::Shrines => &mut self.shrines,
            ObjectKind::Breaches => &mut self.breaches,
            ObjectKind::Abyss => &mut self.abyss,
            ObjectKind::Expedition => &mut self.expedition,
            ObjectKind::Delirium => &mut self.delirium,
            ObjectKind::Ritual => &mut self.ritual,
            ObjectKind::Supplies => &mut self.supplies,
            ObjectKind::VaalBeacons => &mut self.vaal_beacons,
            ObjectKind::BossRooms => &mut self.boss_rooms,
            ObjectKind::Landmarks => &mut self.landmarks,
            ObjectKind::Quest => &mut self.quest,
        }
    }
}

impl Default for ObjectIconStyle {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Hide,
    Show,
    /// A delirium shard shows once the fog reaches it, unless it already burst.
    ShowUnlessDetonated,
}

#[derive(Debug, Clone, Copy)]
struct Hook {
    component: &'static str,
    handler: &'static str,
    action: Action,
}

const fn hook(component: &'static str, handler: &'static str, action: Action) -> Hook {
    Hook {
        component,
        handler,
        action,
    }
}

/// The game swaps a used shrine's icon outside any script. A used shrine is dead, also when
/// the area loads again.
const SHRINE_HOOKS: &[Hook] = &[
    hook("InteractionAction", "on_interaction_started", Action::Hide),
    hook("Life", "on_death", Action::Hide),
    hook("Life", "on_spawned_dead", Action::Hide),
];
const BREACH_HOOKS: &[Hook] = &[
    hook("Transitionable", "on_transition", Action::Hide),
    hook("Transitionable", "create_transitioned", Action::Hide),
];
/// A failed pit greys its icon from the shared part, where no marker code goes.
const ABYSS_PIT_HOOKS: &[Hook] = &[hook("Transitionable", "on_transition_to_3", Action::Hide)];
const QUEST_CHEST_HOOKS: &[Hook] = &[hook("Chest", "on_open", Action::Hide)];
/// What the `hide_on_transition` and `show_on_transition` icon keys do.
const HIDE_ON_TRANSITION: &[Hook] = &[
    hook("Transitionable", "on_transition", Action::Hide),
    hook("Transitionable", "create_transitioned", Action::Hide),
    hook("Transitionable", "on_untransition", Action::Show),
];
const SHOW_ON_TRANSITION: &[Hook] = &[
    hook("Transitionable", "on_transition", Action::Show),
    hook("Transitionable", "create_transitioned", Action::Show),
    hook("Transitionable", "on_untransition", Action::Hide),
];
/// Its `visible` 2 only turns targeting on, so the marker keeps its last state.
const CHYME_RETURN_HOOKS: &[Hook] = &[
    hook("StateMachine", "on_state_visible_0", Action::Hide),
    hook("StateMachine", "create_state_visible_0", Action::Hide),
    hook("StateMachine", "on_state_visible_1", Action::Show),
    hook("StateMachine", "create_state_visible_1", Action::Show),
    hook("Functions", "non_targetable", Action::Hide),
];
/// Its `create_state_visible_1` turns rendering on without showing the game's own icon.
const SIMULACRUM_SHARD_HOOKS: &[Hook] = &[hook(
    "StateMachine",
    "create_state_visible_1",
    Action::ShowUnlessDetonated,
)];
const HOOK_SETS: [&[Hook]; 9] = [
    SHRINE_HOOKS,
    BREACH_HOOKS,
    ABYSS_PIT_HOOKS,
    QUEST_CHEST_HOOKS,
    HIDE_ON_TRANSITION,
    SHOW_ON_TRANSITION,
    DELIRIUM_HOOKS,
    CHYME_RETURN_HOOKS,
    SIMULACRUM_SHARD_HOOKS,
];
const CONSTRUCTION: &str = "on_construction_complete";
const DELETE: &str = "on_delete";

/// Client handlers the patch may add code to.
fn is_hook_key(component: &str, handler: &str) -> bool {
    (component == "BaseEvents" && (handler == CONSTRUCTION || handler == DELETE))
        || HOOK_SETS
            .iter()
            .flat_map(|hooks| hooks.iter())
            .any(|hook| hook.component == component && hook.handler == handler)
}

const DELIRIUM_HOOKS: &[Hook] = &[
    hook(
        "StateMachine",
        "on_state_visible_1",
        Action::ShowUnlessDetonated,
    ),
    hook(
        "StateMachine",
        "create_state_visible_1",
        Action::ShowUnlessDetonated,
    ),
    hook("StateMachine", "on_state_detonate_1", Action::Hide),
    hook("StateMachine", "create_state_detonate_1", Action::Hide),
];

/// Templates each kind starts from. Quest objects are found by their icon instead.
const ROOTS: &[(ObjectKind, &str, &[Hook])] = &[
    (
        ObjectKind::Checkpoints,
        "metadata/miscellaneousobjects/checkpointbase.ot",
        &[],
    ),
    (
        ObjectKind::Checkpoints,
        "metadata/miscellaneousobjects/checkpoints/checkpoint_endgame.ot",
        &[],
    ),
    (
        ObjectKind::Checkpoints,
        "metadata/miscellaneousobjects/checkpoints/checkpoint_incursion.ot",
        &[],
    ),
    (
        ObjectKind::Waypoints,
        "metadata/miscellaneousobjects/waypoint.ot",
        &[],
    ),
    (
        ObjectKind::Waypoints,
        "metadata/miscellaneousobjects/waypoint_longactivationradius.ot",
        &[],
    ),
    (
        ObjectKind::Exits,
        "metadata/miscellaneousobjects/areatransition.ot",
        &[],
    ),
    (
        ObjectKind::Exits,
        "metadata/miscellaneousobjects/delirium/deliriumshardseethingchymereturn.ot",
        CHYME_RETURN_HOOKS,
    ),
    // By path, because finding exits by icon would also take the Sanctum floor end portal.
    (
        ObjectKind::Exits,
        "metadata/doodads/maps/birdlevel/birdportal.ot",
        &[],
    ),
    (
        ObjectKind::Exits,
        "metadata/terrain/gallows/act2/2_10_1/objects/quarrycrane_exitportal.ot",
        &[],
    ),
    (
        ObjectKind::Exits,
        "metadata/terrain/gallows/act2/2_10_2/objects/foundrycrane_exitportal.ot",
        &[],
    ),
    (
        ObjectKind::Exits,
        "metadata/terrain/gallows/act2/2_13/objects/sanctumentrancetransition.ot",
        &[],
    ),
    (
        ObjectKind::Exits,
        "metadata/terrain/gallows/act3/3_10/objects/bosslifttransition.ot",
        &[],
    ),
    (
        ObjectKind::Exits,
        "metadata/terrain/gallows/act3/3_10/objects/continueportal.ot",
        &[],
    ),
    (
        ObjectKind::Exits,
        "metadata/terrain/gallows/act3/3_town/objects/sunkencityentrance.ot",
        &[],
    ),
    (
        ObjectKind::Exits,
        "metadata/terrain/gallows/leagues/incursion/objects/hubtransition.ot",
        &[],
    ),
    (
        ObjectKind::Exits,
        "metadata/terrain/hideouts/bird/objects/laddertransition.ot",
        &[],
    ),
    (
        ObjectKind::Exits,
        "metadata/terrain/hideouts/canopy/objects/canopy_areatransition.ot",
        &[],
    ),
    (
        ObjectKind::Exits,
        "metadata/terrain/missions/hideouts/arenainfinitehunger/objects/sideareaportal.ot",
        &[],
    ),
    (
        ObjectKind::Essences,
        "metadata/miscellaneousobjects/monolith.ot",
        &[],
    ),
    (
        ObjectKind::Essences,
        "metadata/miscellaneousobjects/monolith_landmark.ot",
        &[],
    ),
    (
        ObjectKind::Essences,
        "metadata/miscellaneousobjects/supermonolith.ot",
        &[],
    ),
    (
        ObjectKind::Strongboxes,
        "metadata/chests/strongboxes/strongbox.ot",
        &[],
    ),
    (
        ObjectKind::Strongboxes,
        "metadata/chests/strongboxes/gemstrongbox.ot",
        &[],
    ),
    (
        ObjectKind::Shrines,
        "metadata/shrines/shrine.ot",
        SHRINE_HOOKS,
    ),
    (
        ObjectKind::Shrines,
        "metadata/shrines/darkshrine.ot",
        SHRINE_HOOKS,
    ),
    (
        ObjectKind::Breaches,
        "metadata/miscellaneousobjects/breach/breachobject.ot",
        BREACH_HOOKS,
    ),
    (
        ObjectKind::Breaches,
        "metadata/miscellaneousobjects/breach/endgamebreach.ot",
        BREACH_HOOKS,
    ),
    (
        ObjectKind::Breaches,
        "metadata/miscellaneousobjects/brequel/brequelinitiator.ot",
        &[],
    ),
    (
        ObjectKind::Breaches,
        "metadata/miscellaneousobjects/brequel/brequelstabiliser.ot",
        &[],
    ),
    (
        ObjectKind::Breaches,
        "metadata/miscellaneousobjects/brequel/brequelstabiliserfortress.ot",
        &[],
    ),
    (
        ObjectKind::Abyss,
        "metadata/miscellaneousobjects/abyss/abysscrack.ot",
        &[],
    ),
    (
        ObjectKind::Abyss,
        "metadata/miscellaneousobjects/abyss/abyssnodebase.ot",
        ABYSS_PIT_HOOKS,
    ),
    (
        ObjectKind::Expedition,
        "metadata/miscellaneousobjects/expedition2/expedition2encounter.ot",
        &[],
    ),
    (
        ObjectKind::Delirium,
        "metadata/miscellaneousobjects/delirium/deliriumshardboss.ot",
        DELIRIUM_HOOKS,
    ),
    (
        ObjectKind::Delirium,
        "metadata/miscellaneousobjects/delirium/deliriumshardboss2.ot",
        DELIRIUM_HOOKS,
    ),
    (
        ObjectKind::Delirium,
        "metadata/miscellaneousobjects/delirium/deliriumshardpausefog.ot",
        DELIRIUM_HOOKS,
    ),
    (
        ObjectKind::Delirium,
        "metadata/miscellaneousobjects/delirium/deliriumshardseethingchyme.ot",
        DELIRIUM_HOOKS,
    ),
    (
        ObjectKind::Delirium,
        "metadata/miscellaneousobjects/delirium/deliriumshardeliteupgrade.ot",
        DELIRIUM_HOOKS,
    ),
    (
        ObjectKind::Delirium,
        "metadata/miscellaneousobjects/delirium/deliriummirroredboss.ot",
        DELIRIUM_HOOKS,
    ),
    (
        ObjectKind::Delirium,
        "metadata/miscellaneousobjects/delirium/deliriumbossspawnsgrandmirror.ot",
        DELIRIUM_HOOKS,
    ),
    (
        ObjectKind::Delirium,
        "metadata/miscellaneousobjects/delirium/deliriumadddelimodstorares.ot",
        DELIRIUM_HOOKS,
    ),
    // These show and hide their own icon, which the marker copies.
    (
        ObjectKind::Delirium,
        "metadata/terrain/gallows/leagues/delirium/objects/simulacrumescalationshardboss.ot",
        &[],
    ),
    (
        ObjectKind::Delirium,
        "metadata/terrain/gallows/leagues/delirium/objects/simulacrumescalationshardelite.ot",
        SIMULACRUM_SHARD_HOOKS,
    ),
    (
        ObjectKind::Delirium,
        "metadata/terrain/gallows/leagues/delirium/objects/simulacrumescalationshardmods.ot",
        SIMULACRUM_SHARD_HOOKS,
    ),
    // By path, because a Conquerors mission marker uses the same ConquerorsEncounter icon.
    (
        ObjectKind::Supplies,
        "metadata/chests/conquerors/supplieschestbase.ot",
        &[],
    ),
    (
        ObjectKind::VaalBeacons,
        "metadata/miscellaneousobjects/leagueincursionnew/incursionpedestalencounter.ot",
        &[],
    ),
    (
        ObjectKind::BossRooms,
        "metadata/miscellaneousobjects/bossroomminimapicon.ot",
        &[],
    ),
    (
        ObjectKind::BossRooms,
        "metadata/miscellaneousobjects/bossroomminimapiconsecond.ot",
        &[],
    ),
    // Most maps have no boss room object, only this checkpoint at the arena.
    (
        ObjectKind::BossRooms,
        "metadata/miscellaneousobjects/checkpoints/checkpoint_endgame_boss.ot",
        &[],
    ),
    (
        ObjectKind::Landmarks,
        "metadata/miscellaneousobjects/secretroomminimapicon.ot",
        &[],
    ),
];

#[derive(Debug, Default)]
pub(super) struct ObjectPlan {
    files: HashMap<String, FilePlan>,
    pub(super) far: Option<FarMarkers>,
}

impl ObjectPlan {
    pub(super) fn targets(&self, path: &str) -> bool {
        self.files.contains_key(path) || (self.far.is_some() && far_markers::is_far_file(path))
    }
}

#[derive(Debug)]
struct FilePlan {
    inserts: Vec<Insert>,
    /// Copy the template's own icon calls onto the marker.
    mirror: bool,
    /// `SetMinimapIcon( arg )` arguments that grey out or finish the icon, which hide the marker.
    hide_on_set: Vec<String>,
}

#[derive(Debug)]
struct Insert {
    component: &'static str,
    handler: &'static str,
    code: String,
}

#[derive(Debug, Default)]
struct Template {
    /// The path in the index, which plan keys use.
    path: String,
    /// Every `extends`, in order.
    parents: Vec<String>,
    components: Vec<String>,
    /// Keys of the template's own `MinimapIcon` blocks, the client one last.
    minimap: Option<Vec<(String, String)>>,
    /// Quest flags that put a quest chest in its open state.
    open_flags: Vec<String>,
    /// Arguments of the client part's `SetMinimapIcon` calls.
    set_icons: Vec<String>,
    has_calls: bool,
    /// Any of those calls hides or shows the icon.
    toggles_icon: bool,
    /// Its own client handlers the patch may add to. A child's handler replaces the one it
    /// inherits, so adding one means copying what it replaces.
    handlers: Vec<OwnHandler>,
    /// Bits of the monster script handlers its own client part writes.
    monster_hooks: u16,
}

#[derive(Debug)]
struct OwnHandler {
    component: String,
    name: String,
    body: String,
}

impl Template {
    fn defines(&self, component: &str, handler: &str) -> bool {
        self.handler(component, handler).is_some()
    }

    fn handler(&self, component: &str, handler: &str) -> Option<&OwnHandler> {
        self.handlers
            .iter()
            .find(|own| own.component == component && own.name == handler)
    }

    fn own_lifecycle(&self) -> bool {
        self.defines("BaseEvents", CONSTRUCTION) || self.defines("BaseEvents", DELETE)
    }
}

pub(super) fn wants_object_icons(options: &PatchOptions) -> bool {
    ObjectKind::ALL
        .into_iter()
        .any(|kind| options.enabled(PatchId::ObjectIcons, kind.key()))
}

pub(super) fn plan_object_icons(
    store: &BundleStore,
    index: &BundleIndex,
    templates: &Templates,
    options: &PatchOptions,
    style: &ObjectIconStyle,
) -> ObjectPlan {
    crate::timing!("plan_object_icons");
    if !wants_object_icons(options) {
        return ObjectPlan::default();
    }
    // Without these files the objects still get their marker once they load.
    let far = far_markers::wants_far_markers(options)
        && far_markers::needed_templates().all(|path| templates.0.contains_key(&path))
        && index
            .file_by_path(&far_markers::MODEL.to_ascii_lowercase())
            .is_some();
    let icons = store
        .read_file(index, ICON_TABLE_PATH)
        .map(|bytes| IconTable::parse(&bytes))
        .unwrap_or_default();
    build_plan(&templates.0, &icons, options, style, far)
}

/// Every `metadata/*.ot` template, read once for both marker patches.
#[derive(Debug, Default)]
pub(super) struct Templates(HashMap<String, Template>);

pub(super) fn load_templates(store: &BundleStore, index: &BundleIndex) -> Result<Templates> {
    crate::timing!("load_templates");
    let entries = index.matching_paths_by(is_template);
    let files: Vec<BundleFile> = entries.iter().map(|entry| entry.file).collect();
    let scanned = store.visit_files_batch(index, &files, |i, bytes| {
        Ok(decode_utf16(&bytes)
            .ok()
            .and_then(|text| scan_template(&entries[i].path, &text)))
    })?;
    Ok(Templates(
        scanned
            .into_iter()
            .flatten()
            .map(|template| (template.path.to_ascii_lowercase(), template))
            .collect(),
    ))
}

impl Templates {
    /// Templates that extend `root` at any depth, with the monster script handlers each one
    /// writes itself.
    pub(super) fn descendants(&self, root: &str) -> Vec<(&str, u16)> {
        let mut children: HashMap<&str, Vec<(&str, &Template)>> = HashMap::new();
        for (key, template) in &self.0 {
            for parent in &template.parents {
                children
                    .entry(parent.as_str())
                    .or_default()
                    .push((key.as_str(), template));
            }
        }
        let mut seen = HashSet::from([root]);
        let mut queue = vec![root];
        let mut out = Vec::new();
        while let Some(key) = queue.pop() {
            for &(child_key, child) in children.get(key).into_iter().flatten() {
                if seen.insert(child_key) {
                    queue.push(child_key);
                    out.push((child.path.as_str(), child.monster_hooks));
                }
            }
        }
        out
    }

    /// `None` when the template is missing or failed to decode or scan.
    pub(super) fn shared_components(&self, path: &str) -> Option<&[String]> {
        self.0
            .get(&path.to_ascii_lowercase())
            .map(|template| template.components.as_slice())
    }

    /// `None` when the template is missing or failed to decode or scan.
    pub(super) fn monster_hooks(&self, path: &str) -> Option<(&str, u16)> {
        self.0
            .get(&path.to_ascii_lowercase())
            .map(|template| (template.path.as_str(), template.monster_hooks))
    }
}

#[cfg(test)]
impl Templates {
    pub(super) fn from_texts(files: &[(&str, &str)]) -> Self {
        Self(
            files
                .iter()
                .filter_map(|(path, text)| scan_template(path, text))
                .map(|template| (template.path.to_ascii_lowercase(), template))
                .collect(),
        )
    }
}

/// The `MinimapIcons` row ids, so numbered icons can be named.
#[derive(Debug, Default)]
struct IconTable {
    names: Vec<String>,
}

impl IconTable {
    fn parse(bytes: &[u8]) -> Self {
        let Some(table) = parse_table(bytes) else {
            return Self::default();
        };
        let heap = table.heap();
        let mut icons = Self::default();
        for row in table.rows() {
            let name = row
                .get(..8)
                .and_then(|cell| <[u8; 8]>::try_from(cell).ok())
                .and_then(|cell| usize::try_from(u64::from_le_bytes(cell)).ok())
                .and_then(|offset| utf16le_string_at(heap, offset))
                .unwrap_or_default();
            icons.names.push(name);
        }
        icons
    }
}

#[derive(Debug, Clone, Copy)]
struct Node<'a> {
    key: &'a str,
    kind: ObjectKind,
    /// Hooks of the nearest root at or above this template.
    hooks: &'static [Hook],
    /// This template is the root those hooks come from.
    root: bool,
    owner: bool,
    /// The nearest owner at or above this template.
    owner_key: &'a str,
    /// Owners above this template in its tree.
    level: usize,
}

#[derive(Debug, Default)]
struct IconConfig {
    start_hidden: bool,
    show_flags: Vec<String>,
    hide_flags: Vec<String>,
    show_league_flags: Vec<String>,
    hide_league_flags: Vec<String>,
    hide_on_transition: bool,
    show_on_transition: bool,
}

impl IconConfig {
    const fn has_flags(&self) -> bool {
        !(self.show_flags.is_empty()
            && self.hide_flags.is_empty()
            && self.show_league_flags.is_empty()
            && self.hide_league_flags.is_empty())
    }

    const fn transition_hooks(&self) -> &'static [Hook] {
        match (self.hide_on_transition, self.show_on_transition) {
            (true, _) => HIDE_ON_TRANSITION,
            (false, true) => SHOW_ON_TRANSITION,
            (false, false) => &[],
        }
    }
}

struct Planner<'a> {
    templates: &'a HashMap<String, Template>,
    children: HashMap<&'a str, Vec<&'a str>>,
    icons: &'a IconTable,
    options: &'a PatchOptions,
    style: &'a ObjectIconStyle,
}

fn build_plan(
    templates: &HashMap<String, Template>,
    icons: &IconTable,
    options: &PatchOptions,
    style: &ObjectIconStyle,
    far: bool,
) -> ObjectPlan {
    let mut children: HashMap<&str, Vec<&str>> = HashMap::new();
    for (key, template) in templates {
        for parent in &template.parents {
            if let Some((parent, _)) = templates.get_key_value(parent.as_str()) {
                children
                    .entry(parent.as_str())
                    .or_default()
                    .push(key.as_str());
            }
        }
    }
    for list in children.values_mut() {
        list.sort_unstable();
        list.dedup();
    }
    let planner = Planner {
        templates,
        children,
        icons,
        options,
        style,
    };

    let mut roots: HashMap<&str, (ObjectKind, &'static [Hook])> = HashMap::new();
    for &(kind, path, hooks) in ROOTS {
        if let Some((key, _)) = templates.get_key_value(path) {
            roots.insert(key, (kind, hooks));
        }
    }
    for (key, template) in templates {
        let Some(icon) = own_value(template, "icon") else {
            continue;
        };
        let icon = planner.icon_name(icon);
        let Some(&(_, kind)) = ICON_KINDS
            .iter()
            .find(|(name, _)| icon.eq_ignore_ascii_case(name))
        else {
            continue;
        };
        let hooks = if kind == ObjectKind::Quest && planner.has_component(key, "Chest") {
            QUEST_CHEST_HOOKS
        } else {
            &[]
        };
        roots.entry(key.as_str()).or_insert((kind, hooks));
    }
    let mut tops: Vec<&str> = roots
        .keys()
        .copied()
        .filter(|key| {
            planner
                .ancestors(key)
                .iter()
                .skip(1)
                .all(|ancestor| !roots.contains_key(ancestor))
        })
        .collect();
    tops.sort_unstable();

    let mut plan = ObjectPlan::default();
    if far {
        plan.far = Some(FarMarkers::new(style));
        plan.files.insert(
            far_markers::CHARACTER.to_string(),
            FilePlan {
                inserts: vec![Insert {
                    component: "BaseEvents",
                    handler: CONSTRUCTION,
                    code: far_markers::START.to_string(),
                }],
                mirror: false,
                hide_on_set: Vec::new(),
            },
        );
    }
    let mut claimed: HashSet<&str> = HashSet::new();
    for top in tops {
        planner.plan_tree(top, &roots, &mut claimed, &mut plan);
    }
    plan
}

impl<'a> Planner<'a> {
    /// The template and its ancestors through every `extends`, nearest first.
    fn ancestors(&self, key: &'a str) -> Vec<&'a str> {
        let mut out: Vec<&'a str> = Vec::new();
        let mut stack = vec![key];
        while let Some(next) = stack.pop() {
            let Some((key, template)) = self.templates.get_key_value(next) else {
                continue;
            };
            if out.len() == MAX_CHAIN || out.contains(&key.as_str()) {
                continue;
            }
            out.push(key.as_str());
            stack.extend(template.parents.iter().rev().map(String::as_str));
        }
        out
    }

    fn has_component(&self, key: &'a str, component: &str) -> bool {
        self.ancestors(key).into_iter().any(|ancestor| {
            self.templates[ancestor]
                .components
                .iter()
                .any(|name| name.eq_ignore_ascii_case(component))
        })
    }

    fn icon_name(&self, icon: &'a str) -> &'a str {
        icon.parse::<usize>()
            .ok()
            .and_then(|row| self.icons.names.get(row))
            .filter(|name| !name.is_empty())
            .map_or(icon, String::as_str)
    }

    fn enabled(&self, kind: ObjectKind) -> bool {
        self.options.enabled(PatchId::ObjectIcons, kind.key())
    }

    /// Whether a place holding this template can be marked before its object loads. Flags and
    /// transitions are only known from the loaded object. Doors that start closed and some
    /// secrets hide their own icon, so exits and landmarks that do are left out too.
    fn marks_far(&self, node: &Node<'a>, config: &IconConfig) -> bool {
        self.enabled(node.kind)
            && far_markers::is_far_kind(node.kind)
            && node.hooks.is_empty()
            && !config.start_hidden
            && !config.has_flags()
            && config.transition_hooks().is_empty()
            && !(matches!(node.kind, ObjectKind::Exits | ObjectKind::Landmarks)
                && self
                    .ancestors(node.key)
                    .into_iter()
                    .any(|ancestor| self.templates[ancestor].toggles_icon))
    }

    fn is_quest_chest(&self, node: &Node<'a>) -> bool {
        node.kind == ObjectKind::Quest && self.has_component(node.key, "Chest")
    }

    /// `MinimapIcon` keys as the game merges them, a child's key replacing its parent's. An
    /// open quest chest counts as hidden by its flag.
    fn config(&self, key: &'a str, quest_chest: bool) -> IconConfig {
        let chain = self.ancestors(key);
        let mut merged: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for ancestor in chain.iter().rev() {
            let Some(keys) = &self.templates[*ancestor].minimap else {
                continue;
            };
            let mut replaced: HashSet<&str> = HashSet::new();
            for (name, value) in keys {
                let values = merged.entry(name.as_str()).or_default();
                if replaced.insert(name.as_str()) {
                    values.clear();
                }
                values.push(value.as_str());
            }
        }
        let last = |name: &str| merged.get(name).and_then(|values| values.last().copied());
        let flag = |name: &str| last(name).is_some_and(|value| value.eq_ignore_ascii_case("true"));
        let list = |name: &str| -> Vec<String> {
            merged
                .get(name)
                .map(|values| values.iter().map(|value| (*value).to_string()).collect())
                .unwrap_or_default()
        };
        let mut config = IconConfig {
            start_hidden: flag("start_hidden"),
            show_flags: list("show_flag"),
            hide_flags: list("hide_flag"),
            show_league_flags: list("show_league_flag"),
            hide_league_flags: list("hide_league_flag"),
            hide_on_transition: flag("hide_on_transition"),
            show_on_transition: flag("show_on_transition"),
        };
        if quest_chest
            && let Some(open) = chain
                .iter()
                .map(|ancestor| &self.templates[*ancestor].open_flags)
                .find(|flags| !flags.is_empty())
        {
            for flag in open {
                if !config.hide_flags.contains(flag) {
                    config.hide_flags.push(flag.clone());
                }
            }
        }
        config
    }

    /// What a new handler on `key` would replace: the nearest body up each `extends` line.
    fn inherited(&self, key: &'a str, component: &str, handler: &str) -> Vec<&'a str> {
        let mut bodies: Vec<&'a str> = Vec::new();
        let mut seen: HashSet<&str> = HashSet::new();
        let mut stack: Vec<&'a str> = self.templates[key]
            .parents
            .iter()
            .rev()
            .map(String::as_str)
            .collect();
        while let Some(next) = stack.pop() {
            let Some((parent_key, parent)) = self.templates.get_key_value(next) else {
                continue;
            };
            if seen.len() == MAX_CHAIN || !seen.insert(parent_key.as_str()) {
                continue;
            }
            if parent.defines(component, handler) {
                // A handler written more than once keeps every copy.
                for own in parent
                    .handlers
                    .iter()
                    .filter(|own| own.component == component && own.name == handler)
                {
                    if !bodies.contains(&own.body.as_str()) {
                        bodies.push(own.body.as_str());
                    }
                }
            } else {
                stack.extend(parent.parents.iter().rev().map(String::as_str));
            }
        }
        bodies
    }

    /// Adds `code` to a handler of `key`. A handler the template lacks starts with what it
    /// inherits, which goes into `copied`.
    fn add(
        &self,
        key: &'a str,
        target: (&'static str, &'static str),
        code: String,
        inserts: &mut Vec<Insert>,
        copied: &mut Vec<&'a str>,
    ) {
        let (component, handler) = target;
        if let Some(existing) = inserts
            .iter_mut()
            .find(|insert| insert.component == component && insert.handler == handler)
        {
            existing.code.insert(0, '\n');
            existing.code.insert_str(0, &code);
            return;
        }
        let mut code = code;
        if !self.templates[key].defines(component, handler) {
            for body in self.inherited(key, component, handler) {
                code.push('\n');
                code.push_str(body);
                copied.push(body);
            }
        }
        inserts.push(Insert {
            component,
            handler,
            code,
        });
    }

    fn plan_tree(
        &self,
        top: &'a str,
        roots: &HashMap<&str, (ObjectKind, &'static [Hook])>,
        claimed: &mut HashSet<&'a str>,
        plan: &mut ObjectPlan,
    ) {
        // Without BaseEvents nothing can delete a marker when the object unloads.
        if !self.has_component(top, "BaseEvents") {
            return;
        }
        let nodes = self.walk(top, roots, claimed);
        if !nodes
            .iter()
            .any(|node| node.owner && self.enabled(node.kind))
        {
            return;
        }
        let max_level = nodes
            .iter()
            .filter(|node| node.owner)
            .map(|node| node.level)
            .max()
            .unwrap_or(0);

        let mut icons: Vec<String> = Vec::new();
        let mut owners: HashMap<&str, (IconConfig, usize)> = HashMap::new();
        for node in nodes.iter().filter(|node| node.owner) {
            let marker = self.style.get(node.kind);
            let mut config = self.config(node.key, self.is_quest_chest(node));
            if node.kind == ObjectKind::Delirium || config.show_on_transition {
                config.start_hidden = true;
            }
            let code = icon_code(&mut icons, &marker.id());
            owners.insert(node.key, (config, code));
        }

        let mut has_far = false;
        if let Some(far) = &mut plan.far {
            for node in &nodes {
                if self.marks_far(node, &owners[node.owner_key].0) {
                    far.add(node.key, node.kind);
                    has_far = true;
                }
            }
        }

        let mut files: Vec<(&'a str, FilePlan)> = Vec::new();
        for node in &nodes {
            let template = &self.templates[node.key];
            let mut inserts = Vec::new();
            let mut copied: Vec<&'a str> = Vec::new();
            if let Some((config, icon)) = owners.get(node.key) {
                let enabled = self.enabled(node.kind);
                let code = config_code(node, max_level, config, *icon, enabled);
                self.add(
                    node.key,
                    ("BaseEvents", CONSTRUCTION),
                    code,
                    &mut inserts,
                    &mut copied,
                );
                if enabled && config.has_flags() {
                    inserts.push(Insert {
                        component: "Functions",
                        handler: "tps_obj_poll",
                        code: poll_code(config),
                    });
                }
                self.add(
                    node.key,
                    ("BaseEvents", DELETE),
                    CLEAR.to_string(),
                    &mut inserts,
                    &mut copied,
                );
            }
            // Hooks go where they start, and into any subtype whose own handler replaces it.
            let transition = owners[node.owner_key].0.transition_hooks();
            for (hooks, start) in [(node.hooks, node.root), (transition, node.owner)] {
                for hook in hooks {
                    let here = start
                        || template.parents.len() > 1
                        || template.defines(hook.component, hook.handler);
                    // A client block may only use a component the shared part declares.
                    // Functions is a client script table, not a component.
                    let declared = hook.component == "Functions"
                        || self.has_component(node.key, hook.component);
                    if here && declared {
                        self.add(
                            node.key,
                            (hook.component, hook.handler),
                            action_code(hook.action),
                            &mut inserts,
                            &mut copied,
                        );
                    }
                }
            }

            let mut set_args: Vec<&str> = template.set_icons.iter().map(String::as_str).collect();
            let mut mirror = template.has_calls;
            for body in copied {
                let mask = code_mask(body);
                for call in calls(body, &mask, 0..body.len()) {
                    mirror = true;
                    if let CallKind::Set(arg) = call.kind {
                        set_args.push(arg);
                    }
                }
            }
            let hide_on_set = set_args
                .into_iter()
                .filter(|arg| {
                    let name = self.icon_name(arg);
                    is_inactive(name) || (node.kind == ObjectKind::Quest && !is_quest_icon(name))
                })
                .map(str::to_string)
                .collect();
            if inserts.is_empty() && !mirror {
                continue;
            }
            files.push((
                node.key,
                FilePlan {
                    inserts,
                    mirror,
                    hide_on_set,
                },
            ));
        }

        let mut sync = Some(Insert {
            component: "Functions",
            handler: "tps_obj_sync",
            code: sync_code(&icons, has_far),
        });
        for (key, mut file) in files {
            // The top is an owner, so its file is always here.
            if key == top
                && let Some(sync) = sync.take()
            {
                file.inserts.insert(0, sync);
            }
            plan.files.insert(self.templates[key].path.clone(), file);
        }
    }

    /// The tree under `top`, parents before children. A template another tree already took
    /// stays there.
    fn walk(
        &self,
        top: &'a str,
        roots: &HashMap<&str, (ObjectKind, &'static [Hook])>,
        claimed: &mut HashSet<&'a str>,
    ) -> Vec<Node<'a>> {
        let Some(&(top_kind, top_hooks)) = roots.get(top) else {
            return Vec::new();
        };
        let mut nodes = Vec::new();
        let mut stack = vec![(top, top_kind, top_hooks, top, 0)];
        while let Some((key, kind, hooks, owner_key, level)) = stack.pop() {
            if !claimed.insert(key) {
                continue;
            }
            let template = &self.templates[key];
            let root = roots.get(key);
            let (kind, hooks) = root.copied().unwrap_or((kind, hooks));
            // Every parent's handler runs, and a template's own handler replaces them all, so
            // one that mixes parents gets its own that keeps every parent's code.
            let owner = key == top
                || root.is_some()
                || template.minimap.is_some()
                || template.own_lifecycle()
                || template.parents.len() > 1
                || (!template.open_flags.is_empty()
                    && kind == ObjectKind::Quest
                    && self.has_component(key, "Chest"));
            let owner_key = if owner { key } else { owner_key };
            nodes.push(Node {
                key,
                kind,
                hooks,
                root: root.is_some(),
                owner,
                owner_key,
                level,
            });
            let below = level + usize::from(owner);
            if let Some(children) = self.children.get(key) {
                stack.extend(
                    children
                        .iter()
                        .rev()
                        .map(|child| (*child, kind, hooks, owner_key, below)),
                );
            }
        }
        nodes
    }
}

fn own_value<'a>(template: &'a Template, name: &str) -> Option<&'a str> {
    template
        .minimap
        .as_ref()?
        .iter()
        .rev()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

fn icon_code(icons: &mut Vec<String>, name: &str) -> usize {
    if let Some(code) = icons
        .iter()
        .position(|icon| icon.eq_ignore_ascii_case(name))
    {
        return code;
    }
    icons.push(name.to_string());
    icons.len() - 1
}

/// A quest object that switches to another icon, like a read book's story glyph, is done.
fn is_quest_icon(name: &str) -> bool {
    ICON_KINDS
        .iter()
        .any(|&(icon, kind)| kind == ObjectKind::Quest && icon.eq_ignore_ascii_case(name))
}

/// Greyed out or finished icons, which the marker drops instead of copying.
fn is_inactive(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    [
        "inactive",
        "deactiv",
        "notactive",
        "finished",
        "complete",
        "grey",
    ]
    .iter()
    .any(|word| name.contains(word))
}

const CLEAR: &str = "this.tps_obj_poll_on = 0; IfExists( this.tps_obj, () { this.tps_obj.HideMinimapIcon(); this.tps_obj.Delete(); this.tps_obj = null; } );";
const POLL_SECONDS: &str = "2.0";
const SYNC: &str = "Call( tps_obj_sync );";

fn action_code(action: Action) -> String {
    let set = |visible: u8| format!("this.tps_obj_seen = 1; this.tps_obj_vis = {visible}; {SYNC}");
    match action {
        Action::Hide => set(0),
        Action::Show => set(1),
        Action::ShowUnlessDetonated => format!(
            "IfState( detonate, 0, () {{ {} }}, () {{ {} }} );",
            set(1),
            set(0)
        ),
    }
}

/// Runs whenever a marker setting changes. Variables are set before construction may finish,
/// so nothing spawns until an owner's construction marks the object ready.
fn sync_code(icons: &[String], far: bool) -> String {
    let mut set_icons = String::new();
    for (code, icon) in icons.iter().enumerate() {
        let _ = writeln!(
            set_icons,
            "\t\tIf( this.tps_obj_icon == {code}, () {{ this.tps_obj.SetMinimapIcon( {icon} ); }} );"
        );
    }
    let (far_show, far_hide) = if far {
        (
            format!("\n\t\t{}", far_markers::SHOW),
            format!("\n\t\t{}", far_markers::HIDE),
        )
    } else {
        Default::default()
    };
    format!(
        "IfExists( this.tps_obj_ready, ()
{{
	this.tps_obj_show = 1;
	If( this.tps_obj_vis == 0, () {{ this.tps_obj_show = 0; }} );
	If( this.tps_obj_flag == 1, () {{ this.tps_obj_show = 0; }} );
	If( this.tps_obj_show == 1, ()
	{{
		IfExists( this.tps_obj, {{}}, ()
		{{
			this.tps_obj = SpawnObject( '{MARKER}' );
			this.tps_obj.SetLocation( this.GetLocation(), 1 );
		}} );
{set_icons}		this.tps_obj.ShowMinimapIcon();{far_show}
	}} );
	If( this.tps_obj_show == 0, ()
	{{
		IfExists( this.tps_obj, () {{ this.tps_obj.HideMinimapIcon(); }} );{far_hide}
	}} );
}} );"
    )
}

/// Which owners' handlers run, and in which order, is only known from watching the game. So an
/// owner writes only when no deeper owner has, and a hide that already ran stays.
fn config_code(
    node: &Node<'_>,
    max_level: usize,
    config: &IconConfig,
    icon: usize,
    enabled: bool,
) -> String {
    let mut body = String::new();
    if node.level > 0 {
        let _ = writeln!(body, "this.tps_obj_l{} = 1;", node.level);
    }
    let visible = u8::from(!config.start_hidden);
    let _ = writeln!(
        body,
        "IfExists( this.tps_obj_seen, {{}}, () {{ this.tps_obj_vis = {visible}; }} );"
    );
    let _ = writeln!(body, "this.tps_obj_icon = {icon};");
    let poll = enabled && config.has_flags();
    let _ = writeln!(body, "this.tps_obj_flag = {};", u8::from(!enabled));
    body.push_str("this.tps_obj_ready = 1;\n");
    if poll {
        body.push_str("this.tps_obj_poll_on = 1;\nCall( tps_obj_poll );\n");
    }

    let mut code = body;
    for level in node.level + 1..=max_level {
        let mut wrapped = format!("IfExists( this.tps_obj_l{level}, {{}}, ()\n{{\n");
        for line in code.lines() {
            let _ = writeln!(wrapped, "\t{line}");
        }
        wrapped.push_str("} );\n");
        code = wrapped;
    }
    code.push_str(SYNC);
    code
}

/// Quest flags change while the object stays loaded, so they are checked again every few
/// seconds until the object goes.
fn poll_code(config: &IconConfig) -> String {
    let mut code = String::from("this.tps_obj_flag = 0;\n");
    let hidden = "this.tps_obj_flag = 1;";
    for (check, flags, when_set) in [
        ("IfQuestFlagSet", &config.show_flags, false),
        ("IfQuestFlagSet", &config.hide_flags, true),
        ("IfLeagueQuestFlagSet", &config.show_league_flags, false),
        ("IfLeagueQuestFlagSet", &config.hide_league_flags, true),
    ] {
        for flag in flags {
            let flag = script_name(flag);
            let (then, otherwise) = if when_set { (hidden, "") } else { ("", hidden) };
            let _ = writeln!(
                code,
                "{check}( player, {flag}, {}, {} );",
                branch(then),
                branch(otherwise)
            );
        }
    }
    code.push_str(SYNC);
    let _ = write!(
        code,
        "\nDelay( {POLL_SECONDS}, {{ If( this.tps_obj_poll_on == 1, () {{ Call( tps_obj_poll ); }} ); }} );"
    );
    code
}

fn branch(code: &str) -> String {
    if code.is_empty() {
        "() {}".to_string()
    } else {
        format!("() {{ {code} }}")
    }
}

/// Flag ids go in bare when they look like names, quoted otherwise.
fn script_name(flag: &str) -> String {
    if !flag.is_empty()
        && flag
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    {
        flag.to_string()
    } else {
        format!("'{}'", flag.replace('\'', ""))
    }
}

pub(super) fn object_icons(path: &str, bytes: &[u8], plan: Option<&ObjectPlan>) -> Result<Vec<u8>> {
    if let Some(far) = plan.and_then(|plan| plan.far.as_ref())
        && let Some(out) = far.patch(path, bytes)?
    {
        return Ok(out);
    }
    let Some(file) = plan.and_then(|plan| plan.files.get(path)) else {
        return Ok(bytes.to_vec());
    };
    let text = decode_utf16(bytes)?;
    if text.contains(GUARD) || text.contains(far_markers::GUARD) {
        return Ok(bytes.to_vec());
    }
    Ok(patch_text(&text, file).map_or_else(|| bytes.to_vec(), |out| encode_utf16_bom(&out)))
}

/// `None` leaves the file alone when its braces can't be matched.
fn patch_text(text: &str, file: &FilePlan) -> Option<String> {
    if !balanced(text) {
        return None;
    }
    let mut out = text.to_string();
    for insert in &file.inserts {
        out = insert_code(&out, insert)?;
    }
    // After the inserts, so copied handler bodies get mirrored too. The marker code's own
    // calls are on `this.tps_obj`, which mirroring skips.
    if file.mirror {
        out = mirror_calls(&out, &file.hide_on_set)?;
    }
    balanced(&out).then_some(out)
}

/// Marks which bytes are script, so braces in strings and comments don't count.
fn code_mask(text: &str) -> Vec<bool> {
    #[derive(Clone, Copy, PartialEq)]
    enum State {
        Code,
        Line,
        Block,
        Quote(u8),
    }
    let bytes = text.as_bytes();
    let mut mask = vec![false; bytes.len()];
    let mut state = State::Code;
    let mut i = 0;
    while i < bytes.len() {
        let byte = bytes[i];
        let next = bytes.get(i + 1).copied();
        match state {
            State::Code => match (byte, next) {
                (b'/', Some(b'/')) => {
                    state = State::Line;
                    i += 1;
                }
                (b'/', Some(b'*')) => {
                    state = State::Block;
                    i += 1;
                }
                (b'"' | b'\'', _) => state = State::Quote(byte),
                _ => mask[i] = true,
            },
            State::Line => {
                if byte == b'\n' {
                    state = State::Code;
                }
            }
            State::Block => {
                if byte == b'*' && next == Some(b'/') {
                    state = State::Code;
                    i += 1;
                }
            }
            State::Quote(quote) => {
                if byte == quote {
                    state = State::Code;
                }
            }
        }
        i += 1;
    }
    mask
}

fn balanced(text: &str) -> bool {
    let mask = code_mask(text);
    let mut depth = 0usize;
    for (byte, code) in text.bytes().zip(mask) {
        match (byte, code) {
            (b'{', true) => depth += 1,
            (b'}', true) => match depth.checked_sub(1) {
                Some(next) => depth = next,
                None => return false,
            },
            _ => {}
        }
    }
    depth == 0
}

#[derive(Debug, Clone)]
struct Block {
    name: Range<usize>,
    open: usize,
    close: usize,
}

impl Block {
    const fn inner(&self) -> Range<usize> {
        self.open + 1..self.close
    }
}

/// The `{ }` blocks directly inside `range`, each with the name written before it.
fn blocks(text: &str, mask: &[bool], range: Range<usize>) -> Option<Vec<Block>> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut open = 0;
    for i in range {
        if !mask[i] {
            continue;
        }
        match bytes[i] {
            b'{' => {
                if depth == 0 {
                    open = i;
                }
                depth += 1;
            }
            b'}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    out.push(Block {
                        name: name_before(bytes, mask, open),
                        open,
                        close: i,
                    });
                }
            }
            _ => {}
        }
    }
    (depth == 0).then_some(out)
}

/// The name in `Name {` or `name = {`. Empty for an unnamed block such as `() {`.
fn name_before(bytes: &[u8], mask: &[bool], open: usize) -> Range<usize> {
    let skip_space = |mut end: usize| {
        while end > 0 && (!mask[end - 1] || bytes[end - 1].is_ascii_whitespace()) {
            end -= 1;
        }
        end
    };
    let mut end = skip_space(open);
    if end > 0 && bytes[end - 1] == b'=' {
        end = skip_space(end - 1);
    }
    let mut start = end;
    while start > 0 && is_ident(bytes[start - 1]) {
        start -= 1;
    }
    start..end
}

const fn is_ident(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn scan_template(path: &str, text: &str) -> Option<Template> {
    let mask = code_mask(text);
    let top = blocks(text, &mask, 0..text.len())?;
    let mut template = Template {
        path: path.to_string(),
        parents: parent_paths(text, &mask),
        ..Template::default()
    };
    // A template may split its client part over several `client` blocks.
    let mut clients = Vec::new();
    for block in top {
        let name = &text[block.name.clone()];
        if name == "client" {
            clients.push(block);
            continue;
        }
        if name.is_empty() {
            continue;
        }
        if name == "MinimapIcon" {
            template.minimap = Some(block_keys(&text[block.inner()]));
        }
        if name == "StateMachine" {
            template.open_flags = block_keys(&text[block.inner()])
                .into_iter()
                .filter(|(key, _)| {
                    OPEN_STATES
                        .iter()
                        .any(|state| key.eq_ignore_ascii_case(state))
                })
                .map(|(_, flag)| flag)
                .collect();
        }
        template.components.push(name.to_string());
    }
    for client in clients {
        for call in calls(text, &mask, client.inner()) {
            template.has_calls = true;
            match call.kind {
                CallKind::Set(icon) => template.set_icons.push(icon.to_string()),
                CallKind::Hide | CallKind::Show => template.toggles_icon = true,
            }
        }
        for component in blocks(text, &mask, client.inner())? {
            let component_name = &text[component.name.clone()];
            if component_name == "MinimapIcon" {
                template
                    .minimap
                    .get_or_insert_with(Vec::new)
                    .extend(block_keys(&text[component.inner()]));
                continue;
            }
            for (name, body) in handlers(text, &mask, &component)? {
                template.monster_hooks |= monster_hook_bit(component_name, name);
                if is_hook_key(component_name, name) {
                    template.handlers.push(OwnHandler {
                        component: component_name.to_string(),
                        name: name.to_string(),
                        body: text[body].trim().to_string(),
                    });
                }
            }
        }
    }
    Some(template)
}

/// Shared `StateMachine` keys that tie a quest chest's done states to quest flags.
const OPEN_STATES: [&str; 5] = [
    "per_player_quest_flag_state_open_1",
    "per_player_quest_flag_state_opened_1",
    "per_player_quest_flag_state_openUsed_1",
    "per_player_quest_flag_state_questitemheldhide_1",
    "per_player_quest_flag_state_questdonehide_1",
];

/// `extends` lines before the first block, skipping commented out ones.
fn parent_paths(text: &str, mask: &[bool]) -> Vec<String> {
    let end = text
        .bytes()
        .zip(mask)
        .position(|(byte, code)| *code && byte == b'{')
        .unwrap_or(text.len());
    let mut start = 0;
    let mut lines = Vec::new();
    for line in text[..end].split_inclusive('\n') {
        let at = start + line.len() - line.trim_start().len();
        if mask.get(at).copied().unwrap_or(false) {
            lines.push(line.trim());
        }
        start += line.len();
    }
    lines
        .into_iter()
        .filter_map(|line| line.strip_prefix("extends"))
        .filter_map(|rest| rest.split("//").next())
        .map(|parent| parent.trim().trim_matches('"'))
        .filter(|parent| !parent.is_empty() && !parent.eq_ignore_ascii_case("nothing"))
        .map(|parent| format!("{}.ot", parent.to_ascii_lowercase()))
        .collect()
}

/// `key = value` lines of a block, values without quotes or a trailing comment.
fn block_keys(body: &str) -> Vec<(String, String)> {
    without_comments(body)
        .lines()
        .filter_map(|line| {
            let (key, value) = line.split_once('=')?;
            let key = key.trim();
            let value = value.trim().trim_matches('"').trim();
            (!key.is_empty()).then(|| (key.to_string(), value.to_string()))
        })
        .collect()
}

/// `text` with every comment outside quotes blanked, keeping its line breaks.
pub(super) fn without_comments(text: &str) -> String {
    let mut bytes = text.as_bytes().to_vec();
    let mut quote = None;
    let mut i = 0;
    while i < bytes.len() {
        let byte = bytes[i];
        if let Some(open) = quote {
            if byte == open {
                quote = None;
            }
            i += 1;
            continue;
        }
        let end = match (byte, bytes.get(i + 1)) {
            (b'"' | b'\'', _) => {
                quote = Some(byte);
                i += 1;
                continue;
            }
            (b'/', Some(b'/')) => text[i..].find('\n').map_or(bytes.len(), |at| i + at),
            (b'/', Some(b'*')) => text[i + 2..]
                .find("*/")
                .map_or(bytes.len(), |at| i + at + 4),
            _ => {
                i += 1;
                continue;
            }
        };
        for blank in &mut bytes[i..end] {
            if !matches!(*blank, b'\n' | b'\r') {
                *blank = b' ';
            }
        }
        i = end;
    }
    String::from_utf8(bytes).unwrap_or_default()
}

/// Where a handler's code sits: a `{ }` block or the inside of `"..."`.
#[derive(Debug, Clone)]
enum Slot {
    Block(Block),
    Quoted(Range<usize>),
}

/// The handlers directly inside a component block, by name.
fn handlers<'t>(
    text: &'t str,
    mask: &[bool],
    component: &Block,
) -> Option<Vec<(&'t str, Range<usize>)>> {
    let mut out: Vec<(&str, Range<usize>)> = blocks(text, mask, component.inner())?
        .into_iter()
        .filter(|block| !block.name.is_empty())
        .map(|block| (&text[block.name.clone()], block.inner()))
        .collect();
    out.extend(quoted_handlers(text, mask, component.inner()));
    Some(out)
}

/// `name = "code"` handlers directly inside `range`.
fn quoted_handlers<'t>(
    text: &'t str,
    mask: &[bool],
    range: Range<usize>,
) -> Vec<(&'t str, Range<usize>)> {
    let bytes = text.as_bytes();
    let skip_space = |mut at: usize| {
        while at < range.end && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        at
    };
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut i = range.start;
    while i < range.end {
        if !mask[i] {
            i += 1;
            continue;
        }
        match bytes[i] {
            b'{' => depth += 1,
            b'}' => depth = depth.saturating_sub(1),
            byte if depth == 0 && is_ident(byte) && (i == 0 || !is_ident(bytes[i - 1])) => {
                let start = i;
                while i < range.end && is_ident(bytes[i]) {
                    i += 1;
                }
                let at = skip_space(i);
                if bytes.get(at) == Some(&b'=') {
                    let open = skip_space(at + 1);
                    if open < range.end
                        && bytes[open] == b'"'
                        && let Some(len) = text[open + 1..range.end].find('"')
                    {
                        out.push((&text[start..i], open + 1..open + 1 + len));
                    }
                }
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

#[derive(Debug, PartialEq)]
enum CallKind<'a> {
    Hide,
    Show,
    Set(&'a str),
}

#[derive(Debug)]
struct Call<'a> {
    kind: CallKind<'a>,
    /// Where code can follow the call's statement.
    end: usize,
    needs_semicolon: bool,
}

/// The template's own icon calls inside `range`: bare ones or `this.` ones, never another
/// object's.
fn calls<'a>(text: &'a str, mask: &[bool], range: Range<usize>) -> Vec<Call<'a>> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    for name in ["HideMinimapIcon", "ShowMinimapIcon", "SetMinimapIcon"] {
        for (offset, _) in text[range.clone()].match_indices(name) {
            let start = range.start + offset;
            if !mask[start] || !own_call(bytes, start) {
                continue;
            }
            let mut open = start + name.len();
            while open < bytes.len() && bytes[open].is_ascii_whitespace() {
                open += 1;
            }
            if bytes.get(open) != Some(&b'(') {
                continue;
            }
            let Some(close) = closing_paren(bytes, mask, open) else {
                continue;
            };
            let kind = match name {
                "HideMinimapIcon" => CallKind::Hide,
                "ShowMinimapIcon" => CallKind::Show,
                _ => {
                    let arg = text[open + 1..close]
                        .trim()
                        .trim_matches(['\'', '"'])
                        .trim();
                    if arg.is_empty() || !arg.bytes().all(is_ident) {
                        continue;
                    }
                    CallKind::Set(arg)
                }
            };
            let mut after = close + 1;
            while after < bytes.len() && bytes[after].is_ascii_whitespace() {
                after += 1;
            }
            let (end, needs_semicolon) = if bytes.get(after) == Some(&b';') {
                (after + 1, false)
            } else {
                (close + 1, true)
            };
            out.push(Call {
                kind,
                end,
                needs_semicolon,
            });
        }
    }
    out.sort_by_key(|call| call.end);
    out
}

fn own_call(bytes: &[u8], start: usize) -> bool {
    let before = &bytes[..start];
    match before.last() {
        Some(b'.') => {
            let Some(rest) = before.strip_suffix(b"this.") else {
                return false;
            };
            rest.last()
                .is_none_or(|byte| !is_ident(*byte) && *byte != b'.')
        }
        Some(byte) => !is_ident(*byte),
        None => true,
    }
}

fn closing_paren(bytes: &[u8], mask: &[bool], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (i, byte) in bytes.iter().enumerate().skip(open) {
        if !mask[i] {
            continue;
        }
        match byte {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            b'{' | b'}' | b';' => return None,
            _ => {}
        }
    }
    None
}

fn mirror_calls(text: &str, hide_on_set: &[String]) -> Option<String> {
    let mask = code_mask(text);
    let top = blocks(text, &mask, 0..text.len())?;
    let mut found: Vec<Call<'_>> = top
        .iter()
        .filter(|block| &text[block.name.clone()] == "client")
        .flat_map(|client| calls(text, &mask, client.inner()))
        .collect();
    if found.is_empty()
        && !top
            .iter()
            .any(|block| &text[block.name.clone()] == "client")
    {
        return None;
    }
    found.sort_by_key(|call| call.end);
    let mut out = text.to_string();
    for call in found.into_iter().rev() {
        let code = match call.kind {
            CallKind::Hide => action_code(Action::Hide),
            CallKind::Show => action_code(Action::Show),
            CallKind::Set(arg)
                if hide_on_set
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(arg)) =>
            {
                action_code(Action::Hide)
            }
            CallKind::Set(_) => continue,
        };
        let semicolon = if call.needs_semicolon { ";" } else { "" };
        out.insert_str(call.end, &format!("{semicolon} {code}"));
    }
    Some(out)
}

/// Adds `insert.code` to the start of every copy of a client handler, creating the handler,
/// its component or the client block when missing.
fn insert_code(text: &str, insert: &Insert) -> Option<String> {
    let slots = client_handler_slots(text, insert.component, insert.handler)?;
    if !slots.is_empty() {
        return Some(insert_into_slots(text, slots, &insert.code));
    }
    let mask = code_mask(text);
    let top = blocks(text, &mask, 0..text.len())?;
    let handler_block = || {
        format!(
            "\t\t{} =\r\n\t\t{{\r\n{}\t\t}}\r\n",
            insert.handler,
            indent(&insert.code, 3)
        )
    };
    let component_block = || {
        format!(
            "\t{}\r\n\t{{\r\n{}\t}}\r\n",
            insert.component,
            handler_block()
        )
    };
    let clients: Vec<&Block> = top
        .iter()
        .filter(|block| &text[block.name.clone()] == "client")
        .collect();
    let Some(&client) = clients.first() else {
        let mut out = text.trim_end_matches(['\r', '\n']).to_string();
        out.push_str("\r\n\r\nclient\r\n{\r\n");
        out.push_str(&component_block());
        out.push_str("}\r\n");
        return Some(out);
    };
    let mut components: Vec<Block> = Vec::new();
    for client in &clients {
        components.extend(
            blocks(text, &mask, client.inner())?
                .into_iter()
                .filter(|block| &text[block.name.clone()] == insert.component),
        );
    }
    Some(match components.first() {
        None => splice(text, client.open + 1, &component_block()),
        Some(component) => splice(text, component.open + 1, &handler_block()),
    })
}

/// Inserts from the last copy back, so earlier offsets stay valid.
fn insert_into_slots(text: &str, mut slots: Vec<Slot>, code: &str) -> String {
    slots.sort_by_key(|slot| match slot {
        Slot::Block(block) => block.open,
        Slot::Quoted(range) => range.start,
    });
    let mut out = text.to_string();
    for slot in slots.iter().rev() {
        out = insert_into_slot(&out, slot, code);
    }
    out
}

fn insert_into_slot(text: &str, slot: &Slot, code: &str) -> String {
    match slot {
        Slot::Block(handler) => splice(text, handler.open + 1, &indent(code, 3)),
        Slot::Quoted(quoted) => {
            // `name = "code"` becomes a block that starts with the insert.
            let mut out = String::with_capacity(text.len() + code.len() + 32);
            out.push_str(text[..quoted.start - 1].trim_end());
            out.push_str("\r\n\t\t{\r\n");
            out.push_str(&indent(code, 3));
            out.push_str(&indent(text[quoted.clone()].trim(), 3));
            out.push_str("\t\t}");
            out.push_str(&text[quoted.end + 1..]);
            out
        }
    }
}

fn splice(text: &str, at: usize, add: &str) -> String {
    let mut out = String::with_capacity(text.len() + add.len() + 2);
    out.push_str(&text[..at]);
    out.push_str("\r\n");
    out.push_str(add.trim_end_matches(['\r', '\n']));
    out.push_str(&text[at..]);
    out
}

/// Every copy gets the call since any may run. A new handler would replace the inherited one.
pub(super) fn add_to_own_handlers(
    text: &str,
    calls: &[(&str, &str, &str)],
) -> Option<(String, bool)> {
    if !balanced(text) {
        return None;
    }
    let mut out = text.to_string();
    let mut found_all = true;
    for &(component, handler, code) in calls {
        let slots = client_handler_slots(&out, component, handler)?;
        found_all &= !slots.is_empty();
        out = insert_into_slots(&out, slots, code);
    }
    balanced(&out).then_some((out, found_all))
}

/// Every copy of a client handler, over all `client` blocks and repeated components.
fn client_handler_slots(text: &str, component: &str, handler: &str) -> Option<Vec<Slot>> {
    let mask = code_mask(text);
    let mut slots = Vec::new();
    for client in blocks(text, &mask, 0..text.len())?
        .iter()
        .filter(|block| &text[block.name.clone()] == "client")
    {
        for found in blocks(text, &mask, client.inner())?
            .iter()
            .filter(|block| &text[block.name.clone()] == component)
        {
            slots.extend(
                blocks(text, &mask, found.inner())?
                    .into_iter()
                    .filter(|block| &text[block.name.clone()] == handler)
                    .map(Slot::Block),
            );
            slots.extend(
                quoted_handlers(text, &mask, found.inner())
                    .into_iter()
                    .filter(|(name, _)| *name == handler)
                    .map(|(_, range)| Slot::Quoted(range)),
            );
        }
    }
    Some(slots)
}

fn indent(code: &str, tabs: usize) -> String {
    let prefix = "\t".repeat(tabs);
    let mut out = String::new();
    for line in code.lines() {
        out.push_str(&prefix);
        out.push_str(line);
        out.push_str("\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn template(path: &str, text: &str) -> (String, Template) {
        let template = scan_template(path, &text.replace('\n', "\r\n")).unwrap();
        (path.to_string(), template)
    }

    fn options(on: &[ObjectKind]) -> PatchOptions {
        let mut options = PatchOptions::new();
        for kind in ObjectKind::ALL {
            options.set(PatchId::ObjectIcons, kind.key(), on.contains(&kind));
        }
        options
    }

    fn plan_for(files: &[(&str, &str)], on: &[ObjectKind], style: &ObjectIconStyle) -> ObjectPlan {
        let templates: HashMap<String, Template> = files
            .iter()
            .map(|(path, text)| template(path, text))
            .collect();
        let names: Vec<String> = (0..10).map(|row| format!("Row{row}")).collect();
        let icons = IconTable { names };
        build_plan(&templates, &icons, &options(on), style, false)
    }

    fn patched(plan: &ObjectPlan, path: &str, text: &str) -> String {
        let bytes = encode_utf16_bom(&text.replace('\n', "\r\n"));
        let out = object_icons(path, &bytes, Some(plan)).unwrap();
        decode_utf16(&out).unwrap()
    }

    /// The first `name = { ... }` handler in `text`, braces included.
    fn handler<'t>(text: &'t str, name: &str) -> &'t str {
        block(text, &format!("{name} ="))
    }

    /// The first `{ ... }` block after `head` in `text`, from `head` on.
    fn block<'t>(text: &'t str, head: &str) -> &'t str {
        let start = text.find(head).unwrap_or_else(|| panic!("no {head}"));
        let open = start + text[start..].find('{').unwrap();
        let mut depth = 0;
        for (i, byte) in text[open..].bytes().enumerate() {
            match byte {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return &text[start..=open + i];
                    }
                }
                _ => {}
            }
        }
        panic!("{head} never closes");
    }

    fn assert_cleans_up(text: &str) {
        let delete = handler(text, "on_delete")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        assert!(delete.contains("this.tps_obj_poll_on = 0;"), "{delete}");
        assert!(
            delete.contains(
                "IfExists( this.tps_obj, () { this.tps_obj.HideMinimapIcon(); this.tps_obj.Delete(); this.tps_obj = null; } );"
            ),
            "{delete}"
        );
    }

    fn assert_syncs(text: &str) {
        let sync = handler(text, "tps_obj_sync");
        let steps = [
            "this.tps_obj_show = 1;",
            "If( this.tps_obj_vis == 0, () { this.tps_obj_show = 0; } );",
            "If( this.tps_obj_flag == 1, () { this.tps_obj_show = 0; } );",
            "If( this.tps_obj_show == 1, ()",
            "If( this.tps_obj_show == 0, ()",
        ];
        let mut from = 0;
        for step in steps {
            let at = sync[from..]
                .find(step)
                .unwrap_or_else(|| panic!("{step} missing or out of order in {sync}"));
            from += at + step.len();
            assert_eq!(sync.matches(step).count(), 1, "{step}");
        }
        let shown = block(sync, "If( this.tps_obj_show == 1, ()");
        assert!(shown.contains("this.tps_obj.ShowMinimapIcon();"), "{shown}");
        assert!(!shown.contains("HideMinimapIcon"), "{shown}");
        let hidden = block(sync, "If( this.tps_obj_show == 0, ()");
        assert!(
            hidden.contains("IfExists( this.tps_obj, () { this.tps_obj.HideMinimapIcon(); } );"),
            "{hidden}"
        );
        assert!(!hidden.contains("ShowMinimapIcon"), "{hidden}");
    }

    /// Each poll clears the last result before checking the flags again.
    fn assert_polls_fresh(poll: &str, first_check: &str) {
        let reset = poll.find("this.tps_obj_flag = 0;").expect("flag reset");
        let check = poll.find(first_check).expect("flag check");
        assert!(reset < check, "{poll}");
    }

    fn icon_table(names: &[&str]) -> Vec<u8> {
        let mut rows = Vec::new();
        let mut heap = vec![0xBB; 8];
        for name in names {
            rows.extend_from_slice(&(heap.len() as u64).to_le_bytes());
            rows.extend_from_slice(&[0; 8]);
            heap.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
            heap.extend_from_slice(&[0; 4]);
        }
        let mut bytes = u32::try_from(names.len()).unwrap().to_le_bytes().to_vec();
        bytes.extend(rows);
        bytes.extend(heap);
        bytes
    }

    #[test]
    fn far_markers_cover_only_places_known_before_they_load() {
        const EXIT: &str = "metadata/miscellaneousobjects/areatransition.ot";
        const DOOR: &str = "metadata/doors/door.ot";
        const FLAGGED: &str = "metadata/doors/flagged.ot";
        const CHECKPOINT: &str = "metadata/miscellaneousobjects/checkpointbase.ot";
        const SHRINE: &str = "metadata/shrines/shrine.ot";
        const SECRET: &str = "metadata/miscellaneousobjects/secretroomminimapicon.ot";
        const FOUND: &str = "metadata/secrets/found.ot";
        const LATE: &str = "metadata/secrets/late.ot";
        let base = "version 3\nextends \"nothing\"\n\nBaseEvents\n{\n}\n\nMinimapIcon\n{\n}\n";
        let door = "version 3\nextends \"Metadata/MiscellaneousObjects/AreaTransition\"\n\nclient\n{\n\tBaseEvents\n\t{\n\t\ton_construction_complete = { HideMinimapIcon(); }\n\t}\n}\n";
        let flagged = "version 3\nextends \"Metadata/MiscellaneousObjects/AreaTransition\"\n\nMinimapIcon\n{\n\tshow_flag = \"Open\"\n}\n";
        let secret = |call: &str| {
            format!(
                "version 3\nextends \"Metadata/MiscellaneousObjects/SecretRoomMinimapIcon\"\n\nclient\n{{\n\tStateMachine\n\t{{\n\t\ton_state_a_1 = {{ {call}; }}\n\t}}\n}}\n"
            )
        };
        let found = secret("SetMinimapIcon( LandmarkInactive )");
        let late = secret("ShowMinimapIcon()");
        let files = [
            (EXIT, base),
            (DOOR, door),
            (FLAGGED, flagged),
            (CHECKPOINT, base),
            (SHRINE, base),
            (
                far_markers::CHARACTER,
                "version 3\nextends \"nothing\"\n\nclient\n{\n\tRender\n\t{\n\t}\n}\n",
            ),
            (SECRET, base),
            (FOUND, &found),
            (LATE, &late),
        ];
        let templates: HashMap<String, Template> = files
            .iter()
            .map(|(path, text)| template(path, text))
            .collect();
        let build = |on: &[ObjectKind], far: bool| {
            build_plan(
                &templates,
                &IconTable::default(),
                &options(on),
                &ObjectIconStyle::DEFAULT,
                far,
            )
        };
        let room = |plan: &ObjectPlan| {
            let mut text = "version 36\n".to_string();
            for (path, _) in &files {
                let name = path.trim_end_matches(".ot");
                let _ = writeln!(text, "1 2 0 \"m.ao\" \"{name}\" 0");
            }
            text.push_str("-1\n");
            let path = "metadata/terrain/maps/a/rooms/a.arm";
            let out = object_icons(path, &encode_utf16_bom(&text), Some(plan)).unwrap();
            let out = decode_utf16(&out).unwrap();
            ["spot1", "spot3", "spot4", "zoom_node", "Ruler"]
                .map(|carrier| out.matches(&format!("/{carrier}\"")).count())
        };
        let kinds = [
            ObjectKind::Exits,
            ObjectKind::Checkpoints,
            ObjectKind::Shrines,
        ];

        let plan = build(&kinds, true);
        assert_eq!(room(&plan), [0, 1, 0, 1, 0]);
        let character = patched(&plan, far_markers::CHARACTER, files[5].1);
        assert!(
            far_markers::START
                .lines()
                .all(|line| handler(&character, CONSTRUCTION).contains(line)),
            "{character}"
        );
        let sync = patched(&plan, CHECKPOINT, base);
        let shown = block(&sync, "If( this.tps_obj_show == 1, ()");
        assert!(shown.contains(far_markers::SHOW) && !shown.contains(far_markers::HIDE));
        let hidden = block(&sync, "If( this.tps_obj_show == 0, ()");
        assert!(hidden.contains(far_markers::HIDE) && !hidden.contains(far_markers::SHOW));
        assert_syncs(&sync);
        assert!(!patched(&plan, SHRINE, base).contains(far_markers::GUARD));

        assert_eq!(room(&build(&[ObjectKind::Exits], true)), [0, 0, 0, 1, 0]);
        let landmarks = build(&[ObjectKind::Landmarks], true);
        assert_eq!(room(&landmarks), [0, 0, 0, 0, 2]);
        let plan = build(&kinds, false);
        assert_eq!(room(&plan), [0; 5]);
        assert!(!plan.targets(far_markers::CHARACTER));
        assert!(!plan.targets("metadata/terrain/maps/a/rooms/a.arm"));
        assert!(plan.targets(CHECKPOINT));
        assert!(!patched(&plan, CHECKPOINT, base).contains(far_markers::GUARD));
    }

    #[test]
    fn a_missing_file_leaves_only_the_nearby_markers() {
        const CHECKPOINT: &str = "metadata/miscellaneousobjects/checkpointbase.ot";
        let base = "version 3\r\nextends \"nothing\"\r\n\r\nBaseEvents\r\n{\r\n}\r\n";
        let model = far_markers::MODEL.to_ascii_lowercase();
        let needed: Vec<String> = far_markers::needed_templates().collect();
        assert_eq!(needed.len(), 8);
        let far = |missing: &str, on: &[ObjectKind]| {
            let files: Vec<(&str, &str)> = needed
                .iter()
                .map(String::as_str)
                .chain([CHECKPOINT])
                .filter(|path| *path != missing)
                .map(|path| (path, base))
                .collect();
            let model = if missing == model { "other.ao" } else { &model };
            let plan = plan_object_icons(
                &BundleStore::new("/none"),
                &BundleIndex::for_test_paths(&[(model, "a", 12)]),
                &Templates::from_texts(&files),
                &options(on),
                &ObjectIconStyle::DEFAULT,
            );
            assert_eq!(
                plan.targets(CHECKPOINT),
                on.contains(&ObjectKind::Checkpoints)
            );
            plan.far.is_some()
        };
        assert!(far("", &[ObjectKind::Checkpoints]));
        assert!(!far("", &[ObjectKind::Shrines]));
        for missing in needed.iter().chain([&model]) {
            assert!(!far(missing, &[ObjectKind::Checkpoints]), "{missing}");
        }
    }

    #[test]
    fn the_list_says_which_kinds_show_across_the_whole_map() {
        for kind in ObjectKind::ALL {
            assert_eq!(
                kind.reach() != ObjectReach::Near,
                far_markers::is_far_kind(kind),
                "{kind:?}"
            );
        }
    }

    /// An essence monolith.
    const WAYPOINT: &str = "metadata/miscellaneousobjects/monolith.ot";
    const WAYPOINT_TEXT: &str = "version 3\nextends \"nothing\"\n\nBaseEvents\n{\n}\n\nMinimapIcon\n{\n\ticon = 9\n}\n\nclient\n{\n\tRender\n\t{\n\t}\n}\n";

    #[test]
    fn mask_skips_braces_in_strings_and_comments() {
        let text = "a { /* it's { */ b = \"}\" // }\n c = '{' }";
        assert!(balanced(text));
        let mask = code_mask(text);
        let found = blocks(text, &mask, 0..text.len()).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(&text[found[0].name.clone()], "a");
        assert!(!balanced("a { b } }"));
    }

    #[test]
    fn calls_find_only_the_templates_own_icon_calls() {
        let text = "client\n{\n\tx = { HideMinimapIcon(); this.ShowMinimapIcon() }\n\ty = { obj.HideMinimapIcon(); SetMinimapIconText( a ); SetMinimapIcon( 'AbyssPitInactive' ); }\n\tz = { // HideMinimapIcon();\n\t\tw = \"ShowMinimapIcon()\"; this.tps.HideMinimapIcon(); }\n}";
        let mask = code_mask(text);
        let found = calls(text, &mask, 0..text.len());
        let kinds: Vec<&CallKind<'_>> = found.iter().map(|call| &call.kind).collect();
        assert_eq!(
            kinds,
            [
                &CallKind::Hide,
                &CallKind::Show,
                &CallKind::Set("AbyssPitInactive")
            ]
        );
        assert!(!found[0].needs_semicolon);
        assert!(found[1].needs_semicolon);
    }

    #[test]
    fn insert_merges_into_handlers_or_builds_what_is_missing() {
        let insert = |component, handler| Insert {
            component,
            handler,
            code: "Foo();".to_string(),
        };
        let text =
            "a\r\nclient\n{\r\n\tBaseEvents\r\n\t{\r\n\t\ton_delete = { Bar() }\r\n\t}\r\n}\r\n";
        let merged = insert_code(text, &insert("BaseEvents", "on_delete")).unwrap();
        assert!(merged.contains("on_delete = {\r\n\t\t\tFoo(); Bar() }"));
        let handler = insert_code(text, &insert("BaseEvents", "on_construction_complete")).unwrap();
        assert!(handler.contains(
            "\t{\r\n\t\ton_construction_complete =\r\n\t\t{\r\n\t\t\tFoo();\r\n\t\t}\r\n\t\ton_delete"
        ));
        let component = insert_code(text, &insert("Functions", "tps")).unwrap();
        assert!(component.contains(
            "client\n{\r\n\tFunctions\r\n\t{\r\n\t\ttps =\r\n\t\t{\r\n\t\t\tFoo();\r\n\t\t}\r\n\t}\r\n\tBaseEvents"
        ));
        let appended = insert_code("a\r\n", &insert("BaseEvents", "on_delete")).unwrap();
        assert!(appended.ends_with(
            "a\r\n\r\nclient\r\n{\r\n\tBaseEvents\r\n\t{\r\n\t\ton_delete =\r\n\t\t{\r\n\t\t\tFoo();\r\n\t\t}\r\n\t}\r\n}\r\n"
        ));
        for out in [merged, handler, component, appended] {
            assert!(balanced(&out));
        }
    }

    #[test]
    fn a_root_gets_the_marker_code_and_its_chosen_icon() {
        let plan = plan_for(
            &[(WAYPOINT, WAYPOINT_TEXT)],
            &[ObjectKind::Essences],
            &ObjectIconStyle::DEFAULT,
        );
        let text = patched(&plan, WAYPOINT, WAYPOINT_TEXT);
        assert!(text.contains(&format!("SpawnObject( '{MARKER}' )")));
        assert!(text.contains(
            "If( this.tps_obj_icon == 0, () { this.tps_obj.SetMinimapIcon( LootFilterSmallPurpleHexagon ); } );"
        ));
        assert!(text.contains("on_construction_complete =\r\n\t\t{\r\n\t\t\tIfExists( this.tps_obj_seen, {}, () { this.tps_obj_vis = 1; } );"));
        let construction = handler(&text, "on_construction_complete");
        let icon = construction.find("this.tps_obj_icon = 0;").expect("icon");
        let ready = construction.find("this.tps_obj_ready = 1;").expect("ready");
        let sync = construction.find("Call( tps_obj_sync );").expect("sync");
        assert!(icon < ready && ready < sync, "{construction}");
        assert_cleans_up(&text);
        assert!(balanced(&text));
        assert!(!text.replace("\r\n", "").contains('\n'));

        let again = object_icons(WAYPOINT, &encode_utf16_bom(&text), Some(&plan)).unwrap();
        assert_eq!(decode_utf16(&again).unwrap(), text);
    }

    #[test]
    fn the_chosen_look_picks_the_loot_filter_icon() {
        let mut style = ObjectIconStyle::DEFAULT;
        style.essences = MarkerIcon::new(IconSize::Large, IconColor::Red, IconShape::Star);
        let plan = plan_for(
            &[(WAYPOINT, WAYPOINT_TEXT)],
            &[ObjectKind::Essences],
            &style,
        );
        let text = patched(&plan, WAYPOINT, WAYPOINT_TEXT);
        assert!(text.contains("SetMinimapIcon( LootFilterLargeRedStar )"));
        assert!(!text.contains("Row9") && !text.contains("PurpleHexagon"));
    }

    #[test]
    fn subtypes_mirror_their_icon_calls_and_set_their_own_settings() {
        let child_path = "metadata/miscellaneousobjects/waypointlocked.ot";
        let child = "version 3\nextends \"Metadata/MiscellaneousObjects/Monolith\"\n\nMinimapIcon\n{\n\tshow_flag = \"Has-Key\"\n\thide_flag = Done\n}\n\nclient\n{\n\tStateMachine\n\t{\n\t\tcreate_state_locked_1 = { HideMinimapIcon(); SetMinimapIcon( Row3Inactive ); }\n\t\ton_state_locked_0 = { SetMinimapIcon( 7 ) }\n\t}\n}\n";
        let plan = plan_for(
            &[(WAYPOINT, WAYPOINT_TEXT), (child_path, child)],
            &[ObjectKind::Essences],
            &ObjectIconStyle::DEFAULT,
        );
        let text = patched(&plan, child_path, child);
        let hide = "this.tps_obj_seen = 1; this.tps_obj_vis = 0; Call( tps_obj_sync );";
        assert!(text.contains(&format!(
            "HideMinimapIcon(); {hide} SetMinimapIcon( Row3Inactive ); {hide} }}"
        )));
        // An icon that stays active changes nothing on the marker.
        assert!(text.contains("on_state_locked_0 = { SetMinimapIcon( 7 ) }"));
        assert!(text.contains(
            "IfQuestFlagSet( player, 'Has-Key', () {}, () { this.tps_obj_flag = 1; } );"
        ));
        assert!(
            text.contains("IfQuestFlagSet( player, Done, () { this.tps_obj_flag = 1; }, () {} );")
        );
        assert!(text.contains("this.tps_obj_l1 = 1;"));
        assert!(!text.contains("tps_obj_sync =\r\n"));
        assert!(balanced(&text));

        let root = patched(&plan, WAYPOINT, WAYPOINT_TEXT);
        // The parent skips its settings when the subtype already wrote its own.
        assert!(root.contains(
            "IfExists( this.tps_obj_l1, {}, ()\r\n\t\t\t{\r\n\t\t\t\tIfExists( this.tps_obj_seen"
        ));
        assert!(root.contains("this.tps_obj.SetMinimapIcon( LootFilterSmallPurpleHexagon );"));
        assert!(!root.contains("Row7"));
    }

    #[test]
    fn quest_objects_are_found_by_their_icon() {
        let quest = "metadata/quest/thing.ot";
        let text = "version 3\nextends \"nothing\"\n\nBaseEvents\n{\n}\n\nMinimapIcon\n{\n\ticon = \"QuestObject\"\n}\n";
        let plan = plan_for(
            &[(quest, text)],
            &[ObjectKind::Quest],
            &ObjectIconStyle::DEFAULT,
        );
        assert!(plan.targets(quest));
        let out = patched(&plan, quest, text);
        assert!(out.contains("SetMinimapIcon( LootFilterSmallYellowUpsideDownHouse )"));
        assert!(out.trim_end().ends_with('}'));
    }

    #[test]
    fn ritual_altars_are_found_by_their_icon_and_drop_the_marker_when_done() {
        let altar = "metadata/terrain/leagues/ritual/altar.ot";
        let text = "version 3\nextends \"nothing\"\n\nBaseEvents\n{\n}\n\nMinimapIcon\n{\n\ticon = \"RitualRune\"\n}\n\nclient\n{\n\tStateMachine\n\t{\n\t\ton_state_current_state_3 = { SetMinimapIcon( RitualRuneFinished ); }\n\t}\n}\n";
        let plan = plan_for(
            &[(altar, text)],
            &[ObjectKind::Ritual],
            &ObjectIconStyle::DEFAULT,
        );
        let out = patched(&plan, altar, text);
        assert!(out.contains("this.tps_obj.SetMinimapIcon( LootFilterSmallRedCircle )"));
        assert!(out.contains(
            "SetMinimapIcon( RitualRuneFinished ); this.tps_obj_seen = 1; this.tps_obj_vis = 0;"
        ));
        let none = plan_for(
            &[(altar, text)],
            &[ObjectKind::Quest],
            &ObjectIconStyle::DEFAULT,
        );
        assert!(!none.targets(altar));
    }

    #[test]
    fn missing_components_skip_the_tree_or_the_hook() {
        let no_events = "version 3\nextends \"nothing\"\n\nMinimapIcon\n{\n\ticon = 9\n}\n";
        let plan = plan_for(
            &[(WAYPOINT, no_events)],
            &[ObjectKind::Essences],
            &ObjectIconStyle::DEFAULT,
        );
        assert!(!plan.targets(WAYPOINT));

        let shrine = "metadata/shrines/shrine.ot";
        let without =
            "version 3\nextends \"nothing\"\n\nBaseEvents\n{\n}\n\nMinimapIcon\n{\n\ticon = 7\n}\n";
        let plan = plan_for(
            &[(shrine, without)],
            &[ObjectKind::Shrines],
            &ObjectIconStyle::DEFAULT,
        );
        assert!(!patched(&plan, shrine, without).contains("InteractionAction"));
        let with = without.replace(
            "BaseEvents\n{\n}\n",
            "BaseEvents\n{\n}\n\nInteractionAction\n{\n}\n",
        );
        let plan = plan_for(
            &[(shrine, &with)],
            &[ObjectKind::Shrines],
            &ObjectIconStyle::DEFAULT,
        );
        let out = patched(&plan, shrine, &with);
        assert!(out.contains("on_interaction_started"));
        assert!(!out.contains("on_spawned_dead"));
        let alive = with.replace("BaseEvents\n{\n}\n", "BaseEvents\n{\n}\n\nLife\n{\n}\n");
        let plan = plan_for(
            &[(shrine, &alive)],
            &[ObjectKind::Shrines],
            &ObjectIconStyle::DEFAULT,
        );
        let out = patched(&plan, shrine, &alive);
        assert!(out.contains("on_spawned_dead"));
        assert!(out.contains("on_death"));
    }

    #[test]
    fn a_new_handler_keeps_the_code_it_replaces() {
        let root = WAYPOINT_TEXT.replace(
            "\tRender\n\t{\n\t}\n",
            "\tBaseEvents\n\t{\n\t\ton_construction_complete = { Foo(); SetMinimapIcon( 7 ); }\n\t}\n",
        );
        let child_path = "metadata/miscellaneousobjects/waypointsmall.ot";
        let child = "version 3\nextends \"Metadata/MiscellaneousObjects/Monolith\"\n\nMinimapIcon\n{\n\ticon = 3\n}\n";
        let plan = plan_for(
            &[(WAYPOINT, &root), (child_path, child)],
            &[ObjectKind::Essences],
            &ObjectIconStyle::DEFAULT,
        );
        let text = patched(&plan, child_path, child);
        let start = text.find("on_construction_complete").unwrap();
        let handler = &text[start..];
        let config = handler.find("this.tps_obj_ready = 1;").unwrap();
        let copied = handler.find("Foo();").unwrap();
        assert!(config < copied);
        assert!(handler.contains("Foo(); SetMinimapIcon( 7 );"));
        assert_eq!(patched(&plan, WAYPOINT, &root).matches("Foo();").count(), 1);
    }

    #[test]
    fn every_parent_counts_and_mixed_parents_keep_all_their_code() {
        let mixin_path = "metadata/misc/mixin.ot";
        let mixin = "version 3\nextends \"nothing\"\n\nclient\n{\n\tBaseEvents\n\t{\n\t\ton_construction_complete = { Bar(); }\n\t}\n}\n";
        let mixed_path = "metadata/misc/mixed.ot";
        let mixed = "version 3\nextends \"Metadata/Misc/Mixin\"\nextends \"Metadata/MiscellaneousObjects/Monolith\"\n\nclient\n{\n\tStateMachine\n\t{\n\t\ton_state_off_1 = { HideMinimapIcon(); }\n\t}\n}\n";
        let root = WAYPOINT_TEXT.replace(
            "\tRender\n\t{\n\t}\n",
            "\tBaseEvents\n\t{\n\t\ton_construction_complete = { Baz(); SetMinimapIcon( Row3Inactive ); }\n\t}\n",
        );
        let plan = plan_for(
            &[(WAYPOINT, &root), (mixin_path, mixin), (mixed_path, mixed)],
            &[ObjectKind::Essences],
            &ObjectIconStyle::DEFAULT,
        );
        assert!(!plan.targets(mixin_path));
        let text = patched(&plan, mixed_path, mixed);
        assert!(text.contains("HideMinimapIcon(); this.tps_obj_seen = 1; this.tps_obj_vis = 0;"));
        let construction = handler(&text, "on_construction_complete");
        assert!(construction.contains("this.tps_obj_ready = 1;"));
        assert_eq!(construction.matches("Bar();").count(), 1);
        assert_eq!(construction.matches("Baz();").count(), 1);
        assert!(construction.contains(
            "SetMinimapIcon( Row3Inactive ); this.tps_obj_seen = 1; this.tps_obj_vis = 0;"
        ));
    }

    #[test]
    fn hooks_reach_subtypes_that_replace_the_handler() {
        let breach = "metadata/miscellaneousobjects/breach/breachobject.ot";
        let root = "version 3\nextends \"nothing\"\n\nBaseEvents\n{\n}\n\nTransitionable\n{\n}\n\nMinimapIcon\n{\n\ticon = 4\n}\n\nclient\n{\n\tTransitionable\n\t{\n\t\ton_transition = { A(); }\n\t}\n}\n";
        let child_path = "metadata/miscellaneousobjects/breach/breachsmall.ot";
        let child = "version 3\nextends \"Metadata/MiscellaneousObjects/Breach/BreachObject\"\n\nclient\n{\n\tTransitionable\n\t{\n\t\ton_transition = { B(); }\n\t}\n}\n";
        let plan = plan_for(
            &[(breach, root), (child_path, child)],
            &[ObjectKind::Breaches],
            &ObjectIconStyle::DEFAULT,
        );
        let hide = "this.tps_obj_seen = 1; this.tps_obj_vis = 0; Call( tps_obj_sync );";
        let text = patched(&plan, child_path, child);
        assert!(text.contains(&format!("on_transition = {{\r\n\t\t\t{hide} B(); }}")));
        assert!(!text.contains("A();"));
        let text = patched(&plan, breach, root);
        assert!(text.contains(&format!("on_transition = {{\r\n\t\t\t{hide} A(); }}")));
        assert!(text.contains("create_transitioned"));
    }

    #[test]
    fn quest_flags_are_checked_again_until_the_object_goes() {
        let quest = "metadata/quest/corpse.ot";
        let text = "version 3\nextends \"nothing\"\n\nBaseEvents\n{\n}\n\nMinimapIcon\n{\n\ticon = QuestObject // shown until used\n\thide_flag = Used\n}\n";
        let plan = plan_for(
            &[(quest, text)],
            &[ObjectKind::Quest],
            &ObjectIconStyle::DEFAULT,
        );
        let out = patched(&plan, quest, text);
        assert!(out.contains("this.tps_obj_poll_on = 1;\r\n\t\t\tCall( tps_obj_poll );"));
        let poll = handler(&out, "tps_obj_poll");
        let check = poll
            .find("IfQuestFlagSet( player, Used, () { this.tps_obj_flag = 1; }, () {} );")
            .expect("flag check");
        let sync = poll
            .find("Call( tps_obj_sync );")
            .expect("sync after the checks");
        let again = poll
            .find(
                "Delay( 2.0, { If( this.tps_obj_poll_on == 1, () { Call( tps_obj_poll ); } ); } );",
            )
            .expect("next poll");
        assert!(check < sync && sync < again, "{poll}");
        assert_polls_fresh(poll, "IfQuestFlagSet( player, Used,");
        assert_cleans_up(&out);
        assert_syncs(&out);

        let plain = plan_for(
            &[(WAYPOINT, WAYPOINT_TEXT)],
            &[ObjectKind::Essences],
            &ObjectIconStyle::DEFAULT,
        );
        assert!(!patched(&plain, WAYPOINT, WAYPOINT_TEXT).contains("tps_obj_poll ="));
    }

    #[test]
    fn opened_quest_chests_drop_their_marker() {
        let chest_path = "metadata/chests/chest.ot";
        let chest = "version 3\nextends \"nothing\"\n\nBaseEvents\n{\n}\n\nChest\n{\n}\n";
        let quest_path = "metadata/chests/questchest.ot";
        let quest = "version 3\nextends \"Metadata/Chests/Chest\"\n\nMinimapIcon\n{\n\ticon = QuestObject\n}\n";
        let box_path = "metadata/chests/lutebox.ot";
        let lute = "version 3\nextends \"Metadata/Chests/QuestChest\"\n\nStateMachine\n{\n\tper_player_quest_flag_state_open_1 = \"Delivered\"\n\tper_player_quest_flag_state_openused_1 = \"Used\"\n\tper_player_quest_flag_state_opened_1 = \"Opened\"\n\tper_player_quest_flag_state_questitemheldhide_1 = \"Held\"\n\tper_player_quest_flag_state_questdonehide_1 = \"Done\"\n}\n";
        let plan = plan_for(
            &[(chest_path, chest), (quest_path, quest), (box_path, lute)],
            &[ObjectKind::Quest],
            &ObjectIconStyle::DEFAULT,
        );
        assert!(!plan.targets(chest_path));
        assert!(
            patched(&plan, quest_path, quest).contains(
                "on_open =\r\n\t\t{\r\n\t\t\tthis.tps_obj_seen = 1; this.tps_obj_vis = 0;"
            )
        );
        let check = |flag: &str| {
            format!("IfQuestFlagSet( player, {flag}, () {{ this.tps_obj_flag = 1; }}, () {{}} );")
        };
        let out = patched(&plan, box_path, lute);
        for flag in ["Delivered", "Used", "Opened", "Held", "Done"] {
            assert_eq!(out.matches(&check(flag)).count(), 1, "{flag}");
        }

        let hide_used = lute.replace(
            "\n\nStateMachine",
            "\n\nMinimapIcon\n{\n\thide_flag = Used\n}\n\nStateMachine",
        );
        let plan = plan_for(
            &[
                (chest_path, chest),
                (quest_path, quest),
                (box_path, &hide_used),
            ],
            &[ObjectKind::Quest],
            &ObjectIconStyle::DEFAULT,
        );
        let out = patched(&plan, box_path, &hide_used);
        assert_eq!(out.matches(&check("Used")).count(), 1);
    }

    #[test]
    fn commented_extends_and_repeated_components_are_handled() {
        let text = "version 3\r\n/* extends \"Metadata/Old\" */\r\n// extends \"Metadata/Older\"\r\nextends \"Metadata/New\"\r\n\r\nA\r\n{\r\n}\r\n";
        assert_eq!(parent_paths(text, &code_mask(text)), ["metadata/new.ot"]);

        let insert = Insert {
            component: "StateMachine",
            handler: "on_state_b_1",
            code: "Foo();".to_string(),
        };
        let text = "client\r\n{\r\n\tStateMachine\r\n\t{\r\n\t\ton_state_a_1 = { A(); }\r\n\t}\r\n\tStateMachine\r\n\t{\r\n\t\ton_state_b_1 = { B(); }\r\n\t}\r\n}\r\n";
        let out = insert_code(text, &insert).unwrap();
        assert!(out.contains("on_state_b_1 = {\r\n\t\t\tFoo(); B(); }"));
        assert_eq!(out.matches("on_state_b_1").count(), 1);
    }

    #[test]
    fn quoted_handlers_become_blocks() {
        let insert = Insert {
            component: "StateMachine",
            handler: "on_state_open_1",
            code: "Foo();".to_string(),
        };
        let text = "client\r\n{\r\n\tStateMachine\r\n\t{\r\n\t\ton_state_open_1 = \"Bar( 'x' );\"\r\n\t}\r\n}\r\n";
        let mask = code_mask(text);
        let named = |range: Range<usize>, name: &str| {
            blocks(text, &mask, range)
                .unwrap()
                .into_iter()
                .find(|block| &text[block.name.clone()] == name)
                .unwrap()
        };
        let component = named(named(0..text.len(), "client").inner(), "StateMachine");
        let found = handlers(text, &mask, &component).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(&text[found[0].1.clone()], "Bar( 'x' );");
        let out = insert_code(text, &insert).unwrap();
        assert!(out.contains(
            "on_state_open_1 =\r\n\t\t{\r\n\t\t\tFoo();\r\n\t\t\tBar( 'x' );\r\n\t\t}\r\n\t}"
        ));
        assert!(balanced(&out));
    }

    #[test]
    fn numbered_icons_are_named_through_the_icon_table() {
        let icons = IconTable::parse(&icon_table(&[
            "",
            "QuestObject",
            "RitualRune",
            "ThingInactive",
        ]));
        assert_eq!(
            icons.names,
            ["", "QuestObject", "RitualRune", "ThingInactive"]
        );
        let quest = "metadata/quest/numbered.ot";
        let quest_text = "version 3\nextends \"nothing\"\n\nBaseEvents\n{\n}\n\nMinimapIcon\n{\n\ticon = 1\n}\n\nclient\n{\n\tStateMachine\n\t{\n\t\ton_state_done_1 = { SetMinimapIcon( 3 ); }\n\t}\n}\n";
        let altar = "metadata/terrain/leagues/ritual/numbered.ot";
        let altar_text =
            "version 3\nextends \"nothing\"\n\nBaseEvents\n{\n}\n\nMinimapIcon\n{\n\ticon = 2\n}\n";
        let templates: HashMap<String, Template> = [(quest, quest_text), (altar, altar_text)]
            .iter()
            .map(|(path, text)| template(path, text))
            .collect();
        let plan = build_plan(
            &templates,
            &icons,
            &options(&[ObjectKind::Quest, ObjectKind::Ritual]),
            &ObjectIconStyle::DEFAULT,
            false,
        );
        assert!(plan.targets(quest) && plan.targets(altar));
        let out = patched(&plan, quest, quest_text);
        assert!(out.contains("SetMinimapIcon( 3 ); this.tps_obj_seen = 1; this.tps_obj_vis = 0;"));
        assert!(
            patched(&plan, altar, altar_text)
                .contains("SetMinimapIcon( LootFilterSmallRedCircle )")
        );
    }

    #[test]
    fn delirium_shards_start_hidden_and_follow_the_fog() {
        let shard = "metadata/miscellaneousobjects/delirium/deliriumshardboss.ot";
        let text = "version 3\nextends \"nothing\"\n\nBaseEvents\n{\n}\n\nStateMachine\n{\n}\n\nMinimapIcon\n{\n\ticon = 1\n}\n";
        let plan = plan_for(
            &[(shard, text)],
            &[ObjectKind::Delirium],
            &ObjectIconStyle::DEFAULT,
        );
        let out = patched(&plan, shard, text);
        let config = handler(&out, "on_construction_complete");
        assert!(
            config.contains("IfExists( this.tps_obj_seen, {}, () { this.tps_obj_vis = 0; } );")
        );
        let show = "this.tps_obj_seen = 1; this.tps_obj_vis = 1; Call( tps_obj_sync );";
        let hide = "this.tps_obj_seen = 1; this.tps_obj_vis = 0; Call( tps_obj_sync );";
        for state in ["on_state_visible_1", "create_state_visible_1"] {
            let body = handler(&out, state);
            assert!(
                body.contains(&format!(
                    "IfState( detonate, 0, () {{ {show} }}, () {{ {hide} }} );"
                )),
                "{body}"
            );
        }
        for state in ["on_state_detonate_1", "create_state_detonate_1"] {
            assert!(handler(&out, state).contains(hide), "{state}");
        }
        assert_syncs(&out);
    }

    #[test]
    fn transition_keys_and_league_flags_drive_the_marker() {
        let quest = "metadata/quest/portal.ot";
        let shown = "version 3\nextends \"nothing\"\n\nBaseEvents\n{\n}\n\nTransitionable\n{\n}\n\nMinimapIcon\n{\n\ticon = QuestObject\n\tshow_on_transition = true\n\tshow_league_flag = Open\n\thide_league_flag = Closed\n}\n";
        let plan = plan_for(
            &[(quest, shown)],
            &[ObjectKind::Quest],
            &ObjectIconStyle::DEFAULT,
        );
        let out = patched(&plan, quest, shown);
        let show = "this.tps_obj_seen = 1; this.tps_obj_vis = 1; Call( tps_obj_sync );";
        let hide = "this.tps_obj_seen = 1; this.tps_obj_vis = 0; Call( tps_obj_sync );";
        assert!(
            handler(&out, "on_construction_complete")
                .contains("IfExists( this.tps_obj_seen, {}, () { this.tps_obj_vis = 0; } );")
        );
        assert!(handler(&out, "on_transition").contains(show));
        assert!(handler(&out, "create_transitioned").contains(show));
        assert!(handler(&out, "on_untransition").contains(hide));
        assert_syncs(&out);
        let poll = handler(&out, "tps_obj_poll");
        assert!(poll.contains(
            "IfLeagueQuestFlagSet( player, Open, () {}, () { this.tps_obj_flag = 1; } );"
        ));
        assert_polls_fresh(poll, "IfLeagueQuestFlagSet( player, Open,");
        assert!(poll.contains(
            "IfLeagueQuestFlagSet( player, Closed, () { this.tps_obj_flag = 1; }, () {} );"
        ));

        let hidden = shown.replace("show_on_transition", "hide_on_transition");
        let plan = plan_for(
            &[(quest, &hidden)],
            &[ObjectKind::Quest],
            &ObjectIconStyle::DEFAULT,
        );
        let out = patched(&plan, quest, &hidden);
        assert!(
            handler(&out, "on_construction_complete")
                .contains("IfExists( this.tps_obj_seen, {}, () { this.tps_obj_vis = 1; } );")
        );
        assert!(handler(&out, "on_transition").contains(hide));
        assert!(handler(&out, "on_untransition").contains(show));
    }

    #[test]
    fn every_client_block_is_read_and_edited() {
        let input = WAYPOINT_TEXT.replace(
            "\tRender\n\t{\n\t}\n}\n",
            "\tRender\n\t{\n\t}\n}\n\nclient\n{\n\tBaseEvents\n\t{\n\t\ton_delete = { Gone(); }\n\t}\n\tStateMachine\n\t{\n\t\ton_state_off_1 = { HideMinimapIcon(); }\n\t}\n}\n",
        );
        let plan = plan_for(
            &[(WAYPOINT, &input)],
            &[ObjectKind::Essences],
            &ObjectIconStyle::DEFAULT,
        );
        let out = patched(&plan, WAYPOINT, &input);
        assert_eq!(out.matches("on_delete =").count(), 1, "{out}");
        let delete = handler(&out, "on_delete");
        assert!(
            delete.contains("this.tps_obj_poll_on = 0;") && delete.contains("Gone();"),
            "{delete}"
        );
        assert!(
            out.contains("HideMinimapIcon(); this.tps_obj_seen = 1; this.tps_obj_vis = 0;"),
            "{out}"
        );
        assert!(balanced(&out));
    }

    #[test]
    fn every_copy_of_a_handler_is_edited_and_copied() {
        let input = WAYPOINT_TEXT.replace(
            "\tRender\n\t{\n\t}\n}\n",
            "\tRender\n\t{\n\t}\n\tBaseEvents\n\t{\n\t\ton_delete = { One(); }\n\t\ton_delete = \"Two();\"\n\t}\n}\n\nclient\n{\n\tBaseEvents\n\t{\n\t\ton_delete = { Three(); }\n\t}\n}\n",
        );
        let mixin_path = "metadata/misc/mixin.ot";
        let mixin = "version 3\nextends \"nothing\"\n\nclient\n{\n\tBaseEvents\n\t{\n\t\ton_construction_complete = { Bar(); }\n\t}\n}\n\nclient\n{\n\tBaseEvents\n\t{\n\t\ton_construction_complete = { Qux(); }\n\t}\n}\n";
        let mixed_path = "metadata/misc/mixed.ot";
        let mixed = "version 3\nextends \"Metadata/Misc/Mixin\"\nextends \"Metadata/MiscellaneousObjects/Monolith\"\n";
        let plan = plan_for(
            &[(WAYPOINT, &input), (mixin_path, mixin), (mixed_path, mixed)],
            &[ObjectKind::Essences],
            &ObjectIconStyle::DEFAULT,
        );
        let out = patched(&plan, WAYPOINT, &input);
        assert_eq!(out.matches("on_delete =").count(), 3, "{out}");
        for code in ["One();", "Two();", "Three();"] {
            let delete = &out[..out.find(code).unwrap()];
            let delete = &delete[delete.rfind("on_delete =").unwrap()..];
            assert!(delete.contains("this.tps_obj_poll_on = 0;"), "{delete}");
            assert_eq!(delete.matches("tps_obj_poll_on").count(), 1, "{delete}");
        }
        assert!(balanced(&out));

        let text = patched(&plan, mixed_path, mixed);
        let construction = handler(&text, "on_construction_complete");
        assert!(
            construction.contains("this.tps_obj_ready = 1;"),
            "{construction}"
        );
        assert_eq!(construction.matches("Bar();").count(), 1, "{construction}");
        assert_eq!(construction.matches("Qux();").count(), 1, "{construction}");
    }

    fn collapsed(text: &str) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn a_marked_tree_is_exactly_the_reviewed_script() {
        assert_eq!(ICON_TABLE_PATH, "data/balance/minimapicons.datc64");
        let root_path = "metadata/miscellaneousobjects/breach/breachobject.ot";
        let root = "version 3\nextends \"nothing\"\n\nBaseEvents\n{\n}\n\nTransitionable\n{\n}\n\nMinimapIcon\n{\n\ticon = 4\n\thide_flag = Done\n}\n\nclient\n{\n\tBaseEvents\n\t{\n\t\ton_delete = { Old(); }\n\t}\n}\n";
        let child_path = "metadata/miscellaneousobjects/breach/breachsmall.ot";
        let child = "version 3\nextends \"Metadata/MiscellaneousObjects/Breach/BreachObject\"\n\nMinimapIcon\n{\n\tstart_hidden = true\n}\n\nclient\n{\n\tTransitionable\n\t{\n\t\ton_transition = { ShowMinimapIcon(); }\n\t}\n}\n";
        let grandchild_path = "metadata/miscellaneousobjects/breach/breachquest.ot";
        let grandchild = "version 3\nextends \"Metadata/MiscellaneousObjects/Breach/BreachSmall\"\n\nMinimapIcon\n{\n\ticon = QuestObject\n}\n";
        let plan = plan_for(
            &[
                (root_path, root),
                (child_path, child),
                (grandchild_path, grandchild),
            ],
            &[ObjectKind::Breaches],
            &ObjectIconStyle::DEFAULT,
        );
        let hide = "this.tps_obj_seen = 1; this.tps_obj_vis = 0; Call( tps_obj_sync );";
        let clear = "this.tps_obj_poll_on = 0; IfExists( this.tps_obj, () { this.tps_obj.HideMinimapIcon(); this.tps_obj.Delete(); this.tps_obj = null; } );";
        let poll = "tps_obj_poll = {
            this.tps_obj_flag = 0;
            IfQuestFlagSet( player, Done, () { this.tps_obj_flag = 1; }, () {} );
            Call( tps_obj_sync );
            Delay( 2.0, { If( this.tps_obj_poll_on == 1, () { Call( tps_obj_poll ); } ); } );
        }";
        let expected_root = format!(
            "version 3 extends \"nothing\" BaseEvents {{ }} Transitionable {{ }}
            MinimapIcon {{ icon = 4 hide_flag = Done }}
            client {{
                Transitionable {{
                    create_transitioned = {{ {hide} }}
                    on_transition = {{ {hide} }}
                }}
                Functions {{
                    {poll}
                    tps_obj_sync = {{
                        IfExists( this.tps_obj_ready, () {{
                            this.tps_obj_show = 1;
                            If( this.tps_obj_vis == 0, () {{ this.tps_obj_show = 0; }} );
                            If( this.tps_obj_flag == 1, () {{ this.tps_obj_show = 0; }} );
                            If( this.tps_obj_show == 1, () {{
                                IfExists( this.tps_obj, {{}}, () {{
                                    this.tps_obj = SpawnObject( 'Metadata/Terrain/Gallows/Leagues/Incursion/Objects/MinimapIcons/IncursionRoomMinimapIcon' );
                                    this.tps_obj.SetLocation( this.GetLocation(), 1 );
                                }} );
                                If( this.tps_obj_icon == 0, () {{ this.tps_obj.SetMinimapIcon( LootFilterSmallRedMoon ); }} );
                                If( this.tps_obj_icon == 1, () {{ this.tps_obj.SetMinimapIcon( LootFilterSmallYellowUpsideDownHouse ); }} );
                                this.tps_obj.ShowMinimapIcon();
                            }} );
                            If( this.tps_obj_show == 0, () {{
                                IfExists( this.tps_obj, () {{ this.tps_obj.HideMinimapIcon(); }} );
                            }} );
                        }} );
                    }}
                }}
                BaseEvents {{
                    on_construction_complete = {{
                        IfExists( this.tps_obj_l2, {{}}, () {{
                            IfExists( this.tps_obj_l1, {{}}, () {{
                                IfExists( this.tps_obj_seen, {{}}, () {{ this.tps_obj_vis = 1; }} );
                                this.tps_obj_icon = 0;
                                this.tps_obj_flag = 0;
                                this.tps_obj_ready = 1;
                                this.tps_obj_poll_on = 1;
                                Call( tps_obj_poll );
                            }} );
                        }} );
                        Call( tps_obj_sync );
                    }}
                    on_delete = {{ {clear} Old(); }}
                }}
            }}"
        );
        let expected_child = format!(
            "version 3 extends \"Metadata/MiscellaneousObjects/Breach/BreachObject\"
            MinimapIcon {{ start_hidden = true }}
            client {{
                Functions {{ {poll} }}
                BaseEvents {{
                    on_delete = {{ {clear} Old(); }}
                    on_construction_complete = {{
                        IfExists( this.tps_obj_l2, {{}}, () {{
                            this.tps_obj_l1 = 1;
                            IfExists( this.tps_obj_seen, {{}}, () {{ this.tps_obj_vis = 0; }} );
                            this.tps_obj_icon = 0;
                            this.tps_obj_flag = 0;
                            this.tps_obj_ready = 1;
                            this.tps_obj_poll_on = 1;
                            Call( tps_obj_poll );
                        }} );
                        Call( tps_obj_sync );
                    }}
                }}
                Transitionable {{
                    on_transition = {{ {hide} ShowMinimapIcon(); this.tps_obj_seen = 1; this.tps_obj_vis = 1; Call( tps_obj_sync ); }}
                }}
            }}"
        );
        // The quest kind is off, so its owner keeps the marker hidden and never polls.
        let expected_grandchild = format!(
            "version 3 extends \"Metadata/MiscellaneousObjects/Breach/BreachSmall\"
            MinimapIcon {{ icon = QuestObject }}
            client {{
                BaseEvents {{
                    on_delete = {{ {clear} Old(); }}
                    on_construction_complete = {{
                        this.tps_obj_l2 = 1;
                        IfExists( this.tps_obj_seen, {{}}, () {{ this.tps_obj_vis = 0; }} );
                        this.tps_obj_icon = 1;
                        this.tps_obj_flag = 1;
                        this.tps_obj_ready = 1;
                        Call( tps_obj_sync );
                    }}
                }}
            }}"
        );
        let normal = |text: &str| collapsed(text).replace("( )", "()").replace("{ }", "{}");
        assert_eq!(
            normal(&patched(&plan, root_path, root)),
            normal(&expected_root)
        );
        assert_eq!(
            normal(&patched(&plan, child_path, child)),
            normal(&expected_child)
        );
        assert_eq!(
            normal(&patched(&plan, grandchild_path, grandchild)),
            normal(&expected_grandchild)
        );
    }

    #[test]
    fn every_kind_starts_from_its_roots_with_its_hooks_and_icon() {
        let hide = "this.tps_obj_seen = 1; this.tps_obj_vis = 0; Call( tps_obj_sync );";
        let show = "this.tps_obj_seen = 1; this.tps_obj_vis = 1; Call( tps_obj_sync );";
        let delirium = format!("IfState( detonate, 0, () {{ {show} }}, () {{ {hide} }} );");
        let shrine = [
            ("on_interaction_started", hide),
            ("on_death", hide),
            ("on_spawned_dead", hide),
        ];
        let breach = [("on_transition", hide), ("create_transitioned", hide)];
        let shard = [
            ("on_state_visible_1", delirium.as_str()),
            ("create_state_visible_1", delirium.as_str()),
            ("on_state_detonate_1", hide),
            ("create_state_detonate_1", hide),
        ];
        let simulacrum_shard = [("create_state_visible_1", delirium.as_str())];
        let checkpoint = "LootFilterLargeCyanSquare";
        let essence = "LootFilterSmallPurpleHexagon";
        let strongbox = "LootFilterSmallYellowSquare";
        let red_moon = "LootFilterSmallRedMoon";
        let pentagon = "LootFilterSmallWhitePentagon";
        let triangle = "LootFilterLargeOrangeTriangle";
        let chyme_return = [
            ("on_state_visible_0", hide),
            ("create_state_visible_0", hide),
            ("on_state_visible_1", show),
            ("create_state_visible_1", show),
            ("non_targetable", hide),
        ];
        type Root<'h> = (
            ObjectKind,
            &'static str,
            &'static str,
            &'h [(&'static str, &'h str)],
        );
        let roots: &[Root<'_>] = &[
            (
                ObjectKind::Checkpoints,
                "metadata/miscellaneousobjects/checkpointbase.ot",
                checkpoint,
                &[],
            ),
            (
                ObjectKind::Checkpoints,
                "metadata/miscellaneousobjects/checkpoints/checkpoint_endgame.ot",
                checkpoint,
                &[],
            ),
            (
                ObjectKind::Checkpoints,
                "metadata/miscellaneousobjects/checkpoints/checkpoint_incursion.ot",
                checkpoint,
                &[],
            ),
            (
                ObjectKind::Waypoints,
                "metadata/miscellaneousobjects/waypoint.ot",
                "LootFilterLargeCyanDiamond",
                &[],
            ),
            (
                ObjectKind::Waypoints,
                "metadata/miscellaneousobjects/waypoint_longactivationradius.ot",
                "LootFilterLargeCyanDiamond",
                &[],
            ),
            (
                ObjectKind::Exits,
                "metadata/miscellaneousobjects/areatransition.ot",
                triangle,
                &[],
            ),
            (
                ObjectKind::Exits,
                "metadata/miscellaneousobjects/delirium/deliriumshardseethingchymereturn.ot",
                triangle,
                &chyme_return,
            ),
            (
                ObjectKind::Exits,
                "metadata/doodads/maps/birdlevel/birdportal.ot",
                triangle,
                &[],
            ),
            (
                ObjectKind::Exits,
                "metadata/terrain/gallows/act2/2_10_1/objects/quarrycrane_exitportal.ot",
                triangle,
                &[],
            ),
            (
                ObjectKind::Exits,
                "metadata/terrain/gallows/act2/2_10_2/objects/foundrycrane_exitportal.ot",
                triangle,
                &[],
            ),
            (
                ObjectKind::Exits,
                "metadata/terrain/gallows/act2/2_13/objects/sanctumentrancetransition.ot",
                triangle,
                &[],
            ),
            (
                ObjectKind::Exits,
                "metadata/terrain/gallows/act3/3_10/objects/bosslifttransition.ot",
                triangle,
                &[],
            ),
            (
                ObjectKind::Exits,
                "metadata/terrain/gallows/act3/3_10/objects/continueportal.ot",
                triangle,
                &[],
            ),
            (
                ObjectKind::Exits,
                "metadata/terrain/gallows/act3/3_town/objects/sunkencityentrance.ot",
                triangle,
                &[],
            ),
            (
                ObjectKind::Exits,
                "metadata/terrain/gallows/leagues/incursion/objects/hubtransition.ot",
                triangle,
                &[],
            ),
            (
                ObjectKind::Exits,
                "metadata/terrain/hideouts/bird/objects/laddertransition.ot",
                triangle,
                &[],
            ),
            (
                ObjectKind::Exits,
                "metadata/terrain/hideouts/canopy/objects/canopy_areatransition.ot",
                triangle,
                &[],
            ),
            (
                ObjectKind::Exits,
                "metadata/terrain/missions/hideouts/arenainfinitehunger/objects/sideareaportal.ot",
                triangle,
                &[],
            ),
            (
                ObjectKind::Essences,
                "metadata/miscellaneousobjects/monolith.ot",
                essence,
                &[],
            ),
            (
                ObjectKind::Essences,
                "metadata/miscellaneousobjects/monolith_landmark.ot",
                essence,
                &[],
            ),
            (
                ObjectKind::Essences,
                "metadata/miscellaneousobjects/supermonolith.ot",
                essence,
                &[],
            ),
            (
                ObjectKind::Strongboxes,
                "metadata/chests/strongboxes/strongbox.ot",
                strongbox,
                &[],
            ),
            (
                ObjectKind::Strongboxes,
                "metadata/chests/strongboxes/gemstrongbox.ot",
                strongbox,
                &[],
            ),
            (
                ObjectKind::Shrines,
                "metadata/shrines/shrine.ot",
                "LootFilterSmallBlueCross",
                &shrine,
            ),
            (
                ObjectKind::Shrines,
                "metadata/shrines/darkshrine.ot",
                "LootFilterSmallBlueCross",
                &shrine,
            ),
            (
                ObjectKind::Breaches,
                "metadata/miscellaneousobjects/breach/breachobject.ot",
                red_moon,
                &breach,
            ),
            (
                ObjectKind::Breaches,
                "metadata/miscellaneousobjects/breach/endgamebreach.ot",
                red_moon,
                &breach,
            ),
            (
                ObjectKind::Breaches,
                "metadata/miscellaneousobjects/brequel/brequelinitiator.ot",
                red_moon,
                &[],
            ),
            (
                ObjectKind::Breaches,
                "metadata/miscellaneousobjects/brequel/brequelstabiliser.ot",
                red_moon,
                &[],
            ),
            (
                ObjectKind::Breaches,
                "metadata/miscellaneousobjects/brequel/brequelstabiliserfortress.ot",
                red_moon,
                &[],
            ),
            (
                ObjectKind::Abyss,
                "metadata/miscellaneousobjects/abyss/abysscrack.ot",
                "LootFilterSmallGreenRaindrop",
                &[],
            ),
            (
                ObjectKind::Abyss,
                "metadata/miscellaneousobjects/abyss/abyssnodebase.ot",
                "LootFilterSmallGreenRaindrop",
                &[("on_transition_to_3", hide)],
            ),
            (
                ObjectKind::Expedition,
                "metadata/miscellaneousobjects/expedition2/expedition2encounter.ot",
                "LootFilterSmallBrownKite",
                &[],
            ),
            (
                ObjectKind::Delirium,
                "metadata/miscellaneousobjects/delirium/deliriumshardboss.ot",
                pentagon,
                &shard,
            ),
            (
                ObjectKind::Delirium,
                "metadata/miscellaneousobjects/delirium/deliriumshardboss2.ot",
                pentagon,
                &shard,
            ),
            (
                ObjectKind::Delirium,
                "metadata/miscellaneousobjects/delirium/deliriumshardpausefog.ot",
                pentagon,
                &shard,
            ),
            (
                ObjectKind::Delirium,
                "metadata/miscellaneousobjects/delirium/deliriumshardseethingchyme.ot",
                pentagon,
                &shard,
            ),
            (
                ObjectKind::Delirium,
                "metadata/miscellaneousobjects/delirium/deliriumshardeliteupgrade.ot",
                pentagon,
                &shard,
            ),
            (
                ObjectKind::Delirium,
                "metadata/miscellaneousobjects/delirium/deliriummirroredboss.ot",
                pentagon,
                &shard,
            ),
            (
                ObjectKind::Delirium,
                "metadata/miscellaneousobjects/delirium/deliriumbossspawnsgrandmirror.ot",
                pentagon,
                &shard,
            ),
            (
                ObjectKind::Delirium,
                "metadata/miscellaneousobjects/delirium/deliriumadddelimodstorares.ot",
                pentagon,
                &shard,
            ),
            (
                ObjectKind::Delirium,
                "metadata/terrain/gallows/leagues/delirium/objects/simulacrumescalationshardboss.ot",
                pentagon,
                &[],
            ),
            (
                ObjectKind::Delirium,
                "metadata/terrain/gallows/leagues/delirium/objects/simulacrumescalationshardelite.ot",
                pentagon,
                &simulacrum_shard,
            ),
            (
                ObjectKind::Delirium,
                "metadata/terrain/gallows/leagues/delirium/objects/simulacrumescalationshardmods.ot",
                pentagon,
                &simulacrum_shard,
            ),
            (
                ObjectKind::Supplies,
                "metadata/chests/conquerors/supplieschestbase.ot",
                "LootFilterLargeGreenSquare",
                &[],
            ),
            (
                ObjectKind::VaalBeacons,
                "metadata/miscellaneousobjects/leagueincursionnew/incursionpedestalencounter.ot",
                "LootFilterSmallRedCross",
                &[],
            ),
            (
                ObjectKind::BossRooms,
                "metadata/miscellaneousobjects/bossroomminimapicon.ot",
                "LootFilterLargeRedUpsideDownHouse",
                &[],
            ),
            (
                ObjectKind::BossRooms,
                "metadata/miscellaneousobjects/bossroomminimapiconsecond.ot",
                "LootFilterLargeRedUpsideDownHouse",
                &[],
            ),
            (
                ObjectKind::BossRooms,
                "metadata/miscellaneousobjects/checkpoints/checkpoint_endgame_boss.ot",
                "LootFilterLargeRedUpsideDownHouse",
                &[],
            ),
            (
                ObjectKind::Landmarks,
                "metadata/miscellaneousobjects/secretroomminimapicon.ot",
                "LootFilterSmallCyanUpsideDownHouse",
                &[],
            ),
            (
                ObjectKind::Ritual,
                "metadata/misc/rune.ot",
                "LootFilterSmallRedCircle",
                &[],
            ),
            (
                ObjectKind::Quest,
                "metadata/misc/quest.ot",
                "LootFilterSmallYellowUpsideDownHouse",
                &[],
            ),
            (
                ObjectKind::Quest,
                "metadata/misc/questchest.ot",
                "LootFilterSmallYellowUpsideDownHouse",
                &[("on_open", hide)],
            ),
        ];
        assert_eq!(ROOTS.len(), roots.len() - 3);
        let components = "BaseEvents\n{\n}\n\nTransitionable\n{\n}\n\nLife\n{\n}\n\nInteractionAction\n{\n}\n\nStateMachine\n{\n}\n";
        for &(kind, path, id, hooks) in roots {
            let icon = match kind {
                ObjectKind::Ritual => "RitualRune",
                ObjectKind::Quest => "QuestObject",
                _ => "1",
            };
            let chest = if path.ends_with("questchest.ot") {
                "\nChest\n{\n}\n"
            } else {
                ""
            };
            let text = format!(
                "version 3\nextends \"nothing\"\n\n{components}{chest}\nMinimapIcon\n{{\n\ticon = {icon}\n}}\n"
            );
            let others: Vec<ObjectKind> = ObjectKind::ALL
                .into_iter()
                .filter(|other| *other != kind)
                .collect();
            assert!(
                !plan_for(&[(path, &text)], &others, &ObjectIconStyle::DEFAULT).targets(path),
                "{path}"
            );
            let plan = plan_for(&[(path, &text)], &[kind], &ObjectIconStyle::DEFAULT);
            let out = patched(&plan, path, &text);
            assert!(out.contains(&format!("SetMinimapIcon( {id} )")), "{path}");
            for (name, code) in hooks {
                assert_eq!(
                    collapsed(handler(&out, name)),
                    format!("{name} = {{ {code} }}"),
                    "{path}"
                );
            }
            let actions: usize = hooks
                .iter()
                .map(|(_, code)| code.matches("tps_obj_seen = 1;").count())
                .sum();
            assert_eq!(out.matches("tps_obj_seen = 1;").count(), actions, "{path}");
        }
    }

    const CHEST: &str = "metadata/chests/chest.ot";
    const CHEST_TEXT: &str =
        "version 3\nextends \"nothing\"\n\nBaseEvents\n{\n\tserver_only = true\n}\n\nChest\n{\n}\n";
    const SUPPLIES: &str = "metadata/chests/conquerors/supplieschestbase.ot";
    /// The game's file, with LF line ends like the other fixtures.
    const SUPPLIES_TEXT: &str = "version 3\nextends \"Metadata/Chests/Chest\"\n\nStateMachine\n{\n\tdefine_shared_state =\n\t\"\n\t\tunlocked;\n\t\topened;\n\t\"\n}\n\nMinimapIcon\n{\n\ticon = \"ConquerorsEncounter\"\n}\n\nTriggerableBlockage\n{\n\tstart_blocked = true\n\tsave_as_diff = true\n}\n\n\n\nclient\n{\n\tStateMachine\n\t{\n\t\ton_or_create_state_unlocked_0 = { DisableTargetable(); }\n\t\ton_or_create_state_unlocked_1 = { EnableTargetable(); }\n\t\ton_or_create_state_opened_1 = { SetMinimapIcon( 'ConquerorsEncounterInactive' ); }\n\t}\n\n\tFunctions\n\t{\n\t\tGetSuppliesAudio = { PlaySoundEffect( 'event:/Sound Effects/Gameplay/4.0/Leagues/Conquerors/CoWPickupSuppliesSG', bone:'root_jntBnd' ); }\n\t}\n}";

    #[test]
    fn supply_chests_are_their_own_kind_and_drop_the_marker_when_opened() {
        let campaign = "metadata/chests/conquerors/supplieschestcampaign.ot";
        let strongbox = "metadata/chests/strongboxes/strongbox.ot";
        let mission = "metadata/miscellaneousobjects/conquerors/g1_2encounterminimapicon.ot";
        let files = [
            (CHEST, CHEST_TEXT),
            (SUPPLIES, SUPPLIES_TEXT),
            (
                campaign,
                "version 3\nextends \"Metadata/Chests/Conquerors/SuppliesChestBase\"\n\n",
            ),
            (
                strongbox,
                "version 3\nextends \"Metadata/Chests/Chest\"\n\nMinimapIcon\n{\n\ticon = \"Strongbox\"\n}\n",
            ),
            (
                mission,
                "version 3\nextends \"nothing\"\n\nBaseEvents\n{\n}\n\nMinimapIcon\n{\n\ticon = \"ConquerorsEncounter\"\n}\n",
            ),
        ];
        let plan = plan_for(&files, &[ObjectKind::Supplies], &ObjectIconStyle::DEFAULT);
        assert!(plan.targets(SUPPLIES));
        for path in [CHEST, campaign, strongbox, mission] {
            assert!(!plan.targets(path), "{path}");
        }

        let out = patched(&plan, SUPPLIES, SUPPLIES_TEXT);
        assert!(out.contains("this.tps_obj.SetMinimapIcon( LootFilterLargeGreenSquare )"));
        let out = collapsed(&out);
        assert!(
            out.contains("on_or_create_state_unlocked_0 = { DisableTargetable(); }"),
            "{out}"
        );
        assert!(out.contains(
            "on_or_create_state_opened_1 = { SetMinimapIcon( 'ConquerorsEncounterInactive' ); this.tps_obj_seen = 1; this.tps_obj_vis = 0; Call( tps_obj_sync ); }"
        ), "{out}");
        assert_eq!(out.matches("Functions {").count(), 1, "{out}");
        let functions = block(&out, "Functions {");
        assert!(functions.contains("tps_obj_sync ="), "{functions}");
        assert!(functions.contains("GetSuppliesAudio = {"), "{functions}");
        assert_cleans_up(&out);
        assert!(balanced(&out));

        let strongboxes = plan_for(
            &files,
            &[ObjectKind::Strongboxes],
            &ObjectIconStyle::DEFAULT,
        );
        assert!(strongboxes.targets(strongbox));
        assert!(!strongboxes.targets(SUPPLIES));
    }

    const VAAL_BEACON: &str =
        "metadata/miscellaneousobjects/leagueincursionnew/incursionpedestalencounter.ot";
    /// The parts of the game's file that touch the icon, the construction or the states.
    const VAAL_BEACON_TEXT: &str = r#"version 3
extends "nothing"

BaseEvents
{
	server_only = true
	on_construction_complete = { this.AddNamedTask( 'AnimatedHeightHull' ); globals.number_incursion_vaal_beacons_spawned += 1; }
}

StateMachine
{
	define_shared_checkpoint_state = "activated;"
	per_player_quest_flag_state_open_1 = "IncursionPortalOpen"
}

MinimapIcon
{
	icon = "IncursionArchitectUpgrade"
}

client
{
	Render {}

	StateMachine
	{
		on_or_create_state_activated_2 =
		{
			EnableTargetable();
			PlayAnimation( ready_to_interact_01 );
		}

		on_or_create_state_activated_3 =
		{
			QueueAnimation( idle_01 );
			SetMinimapIcon( IncursionEncounterComplete );
		}
	}

	Functions
	{
		encounter_complete = { EnableTargetable(); }
	}
}
"#;

    #[test]
    fn vaal_beacons_drop_the_marker_when_energised() {
        let shrine = "metadata/miscellaneousobjects/leagueincursionnew/atzirishrineencounter.ot";
        let files = [
            (VAAL_BEACON, VAAL_BEACON_TEXT),
            (
                shrine,
                "version 3\nextends \"nothing\"\n\nBaseEvents\n{\n}\n\nMinimapIcon\n{\n\ticon = \"IncursionArchitectUpgrade\"\n}\n",
            ),
        ];
        let plan = plan_for(
            &files,
            &[ObjectKind::VaalBeacons],
            &ObjectIconStyle::DEFAULT,
        );
        assert!(!plan.targets(shrine));

        let out = patched(&plan, VAAL_BEACON, VAAL_BEACON_TEXT).replace("\r\n", "\n");
        let (shared, client) = out.split_once("\nclient\n").unwrap();
        assert_eq!(
            shared,
            VAAL_BEACON_TEXT.split_once("\nclient\n").unwrap().0,
            "the shared part stays as shipped"
        );
        let client = collapsed(client);
        assert!(client.contains("this.tps_obj.SetMinimapIcon( LootFilterSmallRedCross )"));
        assert!(client.contains(
            "on_or_create_state_activated_2 = { EnableTargetable(); PlayAnimation( ready_to_interact_01 ); }"
        ), "{client}");
        assert!(client.contains(
            "SetMinimapIcon( IncursionEncounterComplete ); this.tps_obj_seen = 1; this.tps_obj_vis = 0; Call( tps_obj_sync ); }"
        ), "{client}");
        assert_eq!(client.matches("Functions {").count(), 1, "{client}");
        assert_cleans_up(&collapsed(&out));
        assert!(balanced(&out));
    }

    #[test]
    fn boss_rooms_drop_the_marker_when_the_boss_dies() {
        let generic = "metadata/miscellaneousobjects/bossroomminimapicon.ot";
        let generic_text = "version 3\nextends \"nothing\"\n\nBaseEvents\n{\n\tserver_only = true\n}\n\nMinimapIcon\n{\n\ticon = \"LootFilterLargeRedUpsideDownHouse\"\n}\n\nStateMachine\n{\n\tdefine_shared_state = \"boss_dead;\"\n}\n\nclient\n{\n\tStateMachine\n\t{\n\t\ton_or_create_state_boss_dead_1 = { SetMinimapIcon( LootFilterLargeGreyUpsideDownHouse ); }\n\t}\n}\n";
        let campaign = "metadata/monsters/crowbell/objects/bossroomminimapicon.ot";
        let campaign_text = "version 3\nextends \"Metadata/MiscellaneousObjects/BossRoomMinimapIcon\"\n\nMinimapIcon\n{\n\ticon = \"CrowbellActive\"\n}\n\nclient\n{\n\tStateMachine\n\t{\n\t\ton_or_create_state_boss_dead_1 = { SetMinimapIcon( CrowbellInactive ); }\n\t}\n}\n";
        let secret = "metadata/miscellaneousobjects/secretroomminimapicon.ot";
        let files = [
            (generic, generic_text),
            (campaign, campaign_text),
            (
                secret,
                "version 3\nextends \"nothing\"\n\nBaseEvents\n{\n}\n\nMinimapIcon\n{\n\ticon = 1\n}\n",
            ),
        ];
        let plan = plan_for(&files, &[ObjectKind::BossRooms], &ObjectIconStyle::DEFAULT);
        assert!(!plan.targets(secret));
        for (path, text, dead) in [
            (generic, generic_text, "LootFilterLargeGreyUpsideDownHouse"),
            (campaign, campaign_text, "CrowbellInactive"),
        ] {
            let out = patched(&plan, path, text);
            assert!(balanced(&out), "{path}");
            let out = collapsed(&out);
            assert!(out.contains(&format!(
                "on_or_create_state_boss_dead_1 = {{ SetMinimapIcon( {dead} ); this.tps_obj_seen = 1; this.tps_obj_vis = 0; Call( tps_obj_sync ); }}"
            )), "{out}");
            assert_cleans_up(&out);
        }
    }

    #[test]
    fn landmarks_drop_the_marker_once_found() {
        let base = "metadata/miscellaneousobjects/secretroomminimapicon.ot";
        let second = "metadata/miscellaneousobjects/secretroomminimapicon2.ot";
        let hut = "metadata/terrain/gallows/act1/1_4/objects/secretroomminimapicon.ot";
        let hut_text = "version 3\nextends \"Metadata/MiscellaneousObjects/SecretRoomMinimapIcon2\"\n\nMinimapIcon\n{\n\ticon = \"OldForestWitchHutLandmarkActive\"\n}\n\nclient\n{\n\tStateMachine\n\t{\n\t\ton_or_create_state_secret_activated_1 = { SetMinimapIcon( OldForestWitchHutLandmarkInactive ); }\n\t}\n}\n";
        let files = [
            (
                base,
                "version 3\nextends \"nothing\"\n\nBaseEvents\n{\n\tserver_only = true\n}\n\nStateMachine\n{\n\tdefine_shared_state = \"secret_activated;\"\n}\n",
            ),
            (
                second,
                "version 3\nextends \"Metadata/MiscellaneousObjects/SecretRoomMinimapIcon\"\n",
            ),
            (hut, hut_text),
        ];
        let plan = plan_for(&files, &[ObjectKind::Landmarks], &ObjectIconStyle::DEFAULT);
        let out = patched(&plan, hut, hut_text);
        assert!(balanced(&out));
        assert!(collapsed(&out).contains(
            "SetMinimapIcon( OldForestWitchHutLandmarkInactive ); this.tps_obj_seen = 1; this.tps_obj_vis = 0; Call( tps_obj_sync ); }"
        ), "{out}");
        assert_cleans_up(&collapsed(&out));

        assert!(!PatchOptions::new().enabled(PatchId::ObjectIcons, ObjectKind::Landmarks.key()));
    }

    const CHYME_RETURN: &str =
        "metadata/miscellaneousobjects/delirium/deliriumshardseethingchymereturn.ot";
    /// The game's file, with LF line ends like the other fixtures.
    const CHYME_RETURN_TEXT: &str = "version 3\nextends \"Metadata/MiscellaneousObjects/AreaTransition\"\n\nPositioned\n{\n\tobject_size = 7\n\tblocking = true\n}\n\nBaseEvents\n{\n\tserver_only = true\n}\n\nAnimated\n{\n\tanimated_object = \"Metadata/Terrain/Doodads/Leagues/Delirium/ColourVariants/Red/Shards01.ao\"\n\tserialise_animation_progress = true\n}\n\nInteractionAction {}\n\nStateMachine\n{\n\tdefine_shared_state = \"visible;\"\n}\n\nMinimapIcon\n{\n\ticon = \"DeliriumShardRedActive\"\n}\n\nPreload {}\n\n\n\nclient\n{\n\tStateMachine\n\t{\n\t\ton_state_visible_0 =\n\t\t{\n\t\t\tDisableRendering();\n\t\t\tDisableTargetable();\n\t\t\tPlayAnimation( off );\n\t\t\tSetLightState( Light_OFF );\n\t\t}\n\n\t\tcreate_state_visible_0 =\n\t\t{\n\t\t\tDisableRendering();\n\t\t\tDisableTargetable();\n\t\t\tPlayAnimation( off );\n\t\t\tSetLightState( Light_OFF );\n\t\t}\n\n\t\ton_state_visible_1 =\n\t\t{\n\t\t\tEnableRendering();\n\t\t\tEnableTargetable();\n\t\t\tSetLightState( Light_ON, 1.0 );\n\t\t}\n\n\t\tcreate_state_visible_1 =\n\t\t{\n\t\t\tEnableRendering();\n\t\t\tEnableTargetable();\n\t\t\tSetLightState( Light_ON );\n\t\t}\n\t\ton_or_create_state_visible_2 = { EnableTargetable(); }\n\t}\n\n\tFunctions\n\t{\n\t\ttargetable = { EnableTargetable(); }\n\n\t\tnon_targetable =\n\t\t{\n\t\t\tDisableTargetable();\n\t\t\tDisableRendering();\n\t\t}\n\t}\n\n\tTargetable {}\n\n\tRender {}\n}";

    #[test]
    fn the_chyme_return_portal_marker_follows_its_rendering() {
        let area = "metadata/miscellaneousobjects/areatransition.ot";
        let area_text = "version 3\nextends \"nothing\"\n\nBaseEvents\n{\n}\n\nMinimapIcon\n{\n\ticon = 18\n}\n";
        let files = [(area, area_text), (CHYME_RETURN, CHYME_RETURN_TEXT)];
        let others: Vec<ObjectKind> = ObjectKind::ALL
            .into_iter()
            .filter(|kind| *kind != ObjectKind::Exits)
            .collect();
        assert!(!plan_for(&files, &others, &ObjectIconStyle::DEFAULT).targets(CHYME_RETURN));

        let plan = plan_for(&files, &[ObjectKind::Exits], &ObjectIconStyle::DEFAULT);
        let out = patched(&plan, CHYME_RETURN, CHYME_RETURN_TEXT);
        let hide = "this.tps_obj_seen = 1; this.tps_obj_vis = 0; Call( tps_obj_sync );";
        let show = "this.tps_obj_seen = 1; this.tps_obj_vis = 1; Call( tps_obj_sync );";
        for (name, code) in [
            ("on_state_visible_0", hide),
            ("create_state_visible_0", hide),
            ("on_state_visible_1", show),
            ("create_state_visible_1", show),
            ("non_targetable", hide),
        ] {
            assert!(
                collapsed(handler(&out, name)).starts_with(&format!("{name} = {{ {code} ")),
                "{name}"
            );
        }
        assert_eq!(out.matches("tps_obj_seen = 1;").count(), 5, "{out}");
        let out = collapsed(&out);
        assert!(
            out.contains("on_or_create_state_visible_2 = { EnableTargetable(); }"),
            "{out}"
        );
        assert!(
            out.contains(&format!(
                "Functions {{ targetable = {{ EnableTargetable(); }} non_targetable = {{ {hide} DisableTargetable(); DisableRendering(); }} }}"
            )),
            "{out}"
        );
        assert!(
            out.contains("IfExists( this.tps_obj_seen, {}, () { this.tps_obj_vis = 1; } );"),
            "{out}"
        );
        assert!(balanced(&out));
    }

    const SIMULACRUM_ELITE: &str =
        "metadata/terrain/gallows/leagues/delirium/objects/simulacrumescalationshardelite.ot";
    /// The game's file with LF line ends, without its description and label, with one art choice.
    const SIMULACRUM_ELITE_TEXT: &str = "version 3\nextends \"nothing\"\n\nPositioned {}\n\nBaseEvents\n{\n\tserver_only = true\n}\n\nAnimated\n{\n\tanimated_object = \"Metadata/Effects/misc/blank.ao\"\n}\n\nInteractionAction {}\n\nStateMachine\n{\n\tdefine_shared_state =\n\t\"\n\t\tvisible;\n\t\tdetonate;\n\t\"\n}\n\nMinimapIcon\n{\n\ticon = \"DeliriumShardPurpleActive\"\n}\n\nPreload {}\n\n\n\nclient\n{\n\tPositioned\n\t{\n\t\ton_initial_position_set = { HideMinimapIcon(); }\n\t}\n\n\tTargetable {}\n\n\tStateMachine\n\t{\n\t\ton_or_create_state_visible_0 = { DisableTargetable(); }\n\n\t\ton_state_visible_1 =\n\t\t{\n\t\t\tEnableRendering();\n\t\t\tShowMinimapIcon();\n\t\t\tCall( choose_ao );\n\t\t\tmy_shard_visual.PlayAnimationAtSpeed( emerge_01, 2.0 );\n\t\t\tmy_shard_visual.QueueAnimation( idle_01 );\n\t\t\tEnableTargetable();\n\t\t}\n\n\t\tcreate_state_visible_1 =\n\t\t{\n\t\t\tEnableRendering();\n\t\t\tIfState( detonate, 0, ()\n\t\t\t{\n\t\t\t\tIfExists( my_shard_visual, (){}, (){ Call( choose_ao ); } );\n\t\t\t\tmy_shard_visual.PlayAnimation( idle_01 );\n\t\t\t\tEnableTargetable();\n\t\t\t}, (){} );\n\t\t}\n\n\t\ton_state_detonate_1 =\n\t\t{\n\t\t\tmy_shard_visual.PlayAnimation( shatter_01 );\n\t\t\tDisableTargetable();\n\t\t\tHideMinimapIcon();\n\t\t}\n\n\t\ton_state_detonate_2 =\n\t\t{\n\t\t\tmy_shard_visual.PlayAnimation( drop_01 );\n\t\t\tDisableTargetable();\n\t\t\tHideMinimapIcon();\n\t\t}\n\n\t\tcreate_state_detonate_2 =\n\t\t{\n\t\t\tmy_shard_visual.PlayAnimation( off );\n\t\t\tDisableTargetable();\n\t\t\tHideMinimapIcon();\n\t\t}\n\t}\n\n\tFunctions\n\t{\n\t\tchoose_ao =\n\t\t{\n\t\t\tDoRandom( (){ this.my_shard_visual = AddAttached( 'Metadata/Terrain/Doodads/Leagues/Delirium/ColourVariants/Purple/SimulacrumShards01.ao', <root>, 0.35 ); } );\n\t\t}\n\t}\n}";

    #[test]
    fn simulacrum_shards_copy_their_own_icon_calls() {
        let files = [(SIMULACRUM_ELITE, SIMULACRUM_ELITE_TEXT)];
        let others: Vec<ObjectKind> = ObjectKind::ALL
            .into_iter()
            .filter(|kind| *kind != ObjectKind::Delirium)
            .collect();
        assert!(!plan_for(&files, &others, &ObjectIconStyle::DEFAULT).targets(SIMULACRUM_ELITE));

        let plan = plan_for(&files, &[ObjectKind::Delirium], &ObjectIconStyle::DEFAULT);
        let out = patched(&plan, SIMULACRUM_ELITE, SIMULACRUM_ELITE_TEXT);
        assert!(out.contains("this.tps_obj.SetMinimapIcon( LootFilterSmallWhitePentagon )"));
        assert!(
            handler(&out, "on_construction_complete")
                .contains("IfExists( this.tps_obj_seen, {}, () { this.tps_obj_vis = 0; } );")
        );
        let hide =
            "HideMinimapIcon(); this.tps_obj_seen = 1; this.tps_obj_vis = 0; Call( tps_obj_sync );";
        let show =
            "ShowMinimapIcon(); this.tps_obj_seen = 1; this.tps_obj_vis = 1; Call( tps_obj_sync );";
        assert!(handler(&out, "on_initial_position_set").contains(hide));
        assert!(handler(&out, "on_state_visible_1").contains(show));
        for name in [
            "on_state_detonate_1",
            "on_state_detonate_2",
            "create_state_detonate_2",
        ] {
            assert!(handler(&out, name).contains(hide), "{name}");
        }
        let created_visible = "IfState( detonate, 0, () { this.tps_obj_seen = 1; this.tps_obj_vis = 1; Call( tps_obj_sync ); }, () { this.tps_obj_seen = 1; this.tps_obj_vis = 0; Call( tps_obj_sync ); } );";
        let created = handler(&out, "create_state_visible_1");
        assert!(created.contains(created_visible), "{created}");
        assert!(created.contains("EnableRendering();"), "{created}");
        assert!(!out.contains("create_state_detonate_1"));
        assert_eq!(out.matches("tps_obj_seen = 1;").count(), 7, "{out}");
        assert_eq!(out.matches("Functions").count(), 1, "{out}");
        let functions = block(&out, "Functions");
        assert!(functions.contains("choose_ao ="), "{functions}");
        assert!(functions.contains("tps_obj_sync ="), "{functions}");
        assert_syncs(&out);
        assert_cleans_up(&out);
        assert!(balanced(&out));
    }

    #[test]
    fn default_markers_differ_in_color_or_shape() {
        use super::super::monster_icons::{MonsterIconStyle, Rarity};
        let looks: Vec<(IconColor, IconShape)> = ObjectKind::ALL
            .into_iter()
            .map(|kind| ObjectIconStyle::DEFAULT.get(kind))
            .chain(
                Rarity::ALL
                    .into_iter()
                    .map(|rarity| MonsterIconStyle::DEFAULT.get(rarity)),
            )
            .map(|marker| (marker.color, marker.shape))
            .collect();
        let unique: HashSet<_> = looks.iter().collect();
        assert_eq!(unique.len(), looks.len(), "{looks:?}");
    }

    #[test]
    fn hide_on_transition_hides_and_shows_again() {
        let text = WAYPOINT_TEXT
            .replace(
                "\tRender\n\t{\n\t}\n}\n",
                "\tRender\n\t{\n\t}\n}\n\nTransitionable\n{\n}\n",
            )
            .replace("\ticon = 9\n", "\ticon = 9\n\thide_on_transition = true\n");
        let plan = plan_for(
            &[(WAYPOINT, &text)],
            &[ObjectKind::Essences],
            &ObjectIconStyle::DEFAULT,
        );
        let out = patched(&plan, WAYPOINT, &text);
        let client = &out[out.find("client").unwrap()..];
        let action = |visible: u8| {
            format!("this.tps_obj_seen = 1; this.tps_obj_vis = {visible}; Call( tps_obj_sync );")
        };
        for (name, visible) in [
            ("on_transition", 0),
            ("create_transitioned", 0),
            ("on_untransition", 1),
        ] {
            assert_eq!(
                collapsed(handler(client, name)),
                format!("{name} = {{ {} }}", action(visible))
            );
        }
        assert!(out.contains("IfExists( this.tps_obj_seen, {}, () { this.tps_obj_vis = 1; } );"));
    }

    #[test]
    fn child_icon_keys_win_and_client_icon_keys_count() {
        let root = WAYPOINT_TEXT.replace("\ticon = 9\n", "\ticon = 9\n\tstart_hidden = true\n");
        let child_path = "metadata/miscellaneousobjects/monolithshown.ot";
        let child = "version 3\nextends \"Metadata/MiscellaneousObjects/Monolith\"\n\nMinimapIcon\n{\n\tstart_hidden = false\n}\n";
        let flagged_path = "metadata/miscellaneousobjects/monolithflagged.ot";
        let flagged = "version 3\nextends \"Metadata/MiscellaneousObjects/Monolith\"\n\nclient\n{\n\tMinimapIcon\n\t{\n\t\thide_flag = Done\n\t}\n}\n";
        let plan = plan_for(
            &[
                (WAYPOINT, &root),
                (child_path, child),
                (flagged_path, flagged),
            ],
            &[ObjectKind::Essences],
            &ObjectIconStyle::DEFAULT,
        );
        let seen = |visible: u8| {
            format!("IfExists( this.tps_obj_seen, {{}}, () {{ this.tps_obj_vis = {visible}; }} );")
        };
        assert!(patched(&plan, WAYPOINT, &root).contains(&seen(0)));
        assert!(patched(&plan, child_path, child).contains(&seen(1)));
        let out = patched(&plan, flagged_path, flagged);
        assert!(out.contains(&seen(0)), "{out}");
        assert!(
            out.contains("IfQuestFlagSet( player, Done, () { this.tps_obj_flag = 1; }, () {} );"),
            "{out}"
        );
    }

    #[test]
    fn subtypes_with_their_own_construction_or_two_parents_get_the_marker() {
        let breach = "metadata/miscellaneousobjects/breach/breachobject.ot";
        let root = "version 3\nextends \"nothing\"\n\nBaseEvents\n{\n}\n\nTransitionable\n{\n}\n\nMinimapIcon\n{\n\ticon = 4\n}\n";
        let own_path = "metadata/miscellaneousobjects/breach/breachown.ot";
        let own = "version 3\nextends \"Metadata/MiscellaneousObjects/Breach/BreachObject\"\n\nclient\n{\n\tBaseEvents\n\t{\n\t\ton_construction_complete = { Foo(); }\n\t}\n}\n";
        let mixin_path = "metadata/misc/mixin.ot";
        let mixin = "version 3\nextends \"nothing\"\n";
        let mixed_path = "metadata/misc/mixedbreach.ot";
        let mixed = "version 3\nextends \"Metadata/Misc/Mixin\"\nextends \"Metadata/MiscellaneousObjects/Breach/BreachObject\"\n";
        let plan = plan_for(
            &[
                (breach, root),
                (own_path, own),
                (mixin_path, mixin),
                (mixed_path, mixed),
            ],
            &[ObjectKind::Breaches],
            &ObjectIconStyle::DEFAULT,
        );
        let construction = collapsed(handler(
            &patched(&plan, own_path, own),
            "on_construction_complete",
        ));
        assert!(
            construction.contains("this.tps_obj_ready = 1;"),
            "{construction}"
        );
        assert!(
            construction.ends_with("Call( tps_obj_sync ); Foo(); }"),
            "{construction}"
        );
        let out = patched(&plan, mixed_path, mixed);
        let hide = "this.tps_obj_seen = 1; this.tps_obj_vis = 0; Call( tps_obj_sync );";
        for name in ["on_transition", "create_transitioned"] {
            assert_eq!(
                collapsed(handler(&out, name)),
                format!("{name} = {{ {hide} }}"),
                "{out}"
            );
        }
    }

    #[test]
    fn a_quest_object_that_drops_its_quest_icon_drops_the_marker() {
        let path = "metadata/quest/book.ot";
        let text = "version 3\nextends \"nothing\"\n\nBaseEvents\n{\n}\n\nMinimapIcon\n{\n\ticon = QuestObject\n}\n\nclient\n{\n\tStateMachine\n\t{\n\t\ton_state_read_1 = { SetMinimapIcon( StoryGlyph ); }\n\t\ton_state_read_0 = { SetMinimapIcon( QuestObject ); }\n\t}\n}\n";
        let plan = plan_for(
            &[(path, text)],
            &[ObjectKind::Quest],
            &ObjectIconStyle::DEFAULT,
        );
        let out = collapsed(&patched(&plan, path, text));
        let hide = "this.tps_obj_seen = 1; this.tps_obj_vis = 0; Call( tps_obj_sync );";
        assert!(
            out.contains(&format!(
                "on_state_read_1 = {{ SetMinimapIcon( StoryGlyph ); {hide} }}"
            )),
            "{out}"
        );
        assert!(
            out.contains("on_state_read_0 = { SetMinimapIcon( QuestObject ); }"),
            "{out}"
        );

        let ritual = text
            .replace("QuestObject", "RitualRune")
            .replace("StoryGlyph", "Other");
        let plan = plan_for(
            &[(path, &ritual)],
            &[ObjectKind::Ritual],
            &ObjectIconStyle::DEFAULT,
        );
        assert!(
            collapsed(&patched(&plan, path, &ritual))
                .contains("on_state_read_1 = { SetMinimapIcon( Other ); }")
        );
    }

    #[test]
    fn commented_out_settings_are_ignored() {
        let path = "metadata/quest/unrelated.ot";
        let text = "version 3\nextends \"nothing\"\n\nBaseEvents\n{\n}\n\nMinimapIcon\n{\n\ticon = OtherIcon\n\t/*\n\ticon = QuestObject\n\t*/\n}\n";
        let plan = plan_for(
            &[(path, text)],
            &[ObjectKind::Quest],
            &ObjectIconStyle::DEFAULT,
        );
        assert!(!plan.targets(path));

        let quest = "metadata/quest/corpse.ot";
        let text = "version 3\nextends \"nothing\"\n\nBaseEvents\n{\n}\n\nMinimapIcon\n{\n\ticon = QuestObject /* was Other */\n\t/* hide_flag = Old */ hide_flag = \"New // flag\" // don't use \"Old\"\n}\n\nStateMachine\n{\n\t/*\n\tper_player_quest_flag_state_open_1 = \"Gone\"\n\t*/\n}\n";
        let plan = plan_for(
            &[(quest, text)],
            &[ObjectKind::Quest],
            &ObjectIconStyle::DEFAULT,
        );
        let out = patched(&plan, quest, text);
        let poll = handler(&out, "tps_obj_poll");
        assert!(
            poll.contains("IfQuestFlagSet( player, 'New // flag',"),
            "{poll}"
        );
        assert!(!poll.contains("Old") && !poll.contains("Gone"), "{poll}");
    }

    #[test]
    fn unchecked_kinds_change_nothing() {
        let plan = plan_for(
            &[(WAYPOINT, WAYPOINT_TEXT)],
            &[ObjectKind::Exits],
            &ObjectIconStyle::DEFAULT,
        );
        assert!(!plan.targets(WAYPOINT));
    }

    #[test]
    fn inactive_icon_names_are_recognized() {
        for name in [
            "AbyssPitInactive",
            "TitanGrottoEntranceInActive",
            "DeliriumShardRedDeactive",
            "Expedition2RemnantDeactivated",
        ] {
            assert!(is_inactive(name), "{name}");
        }
        assert!(is_inactive("RitualRuneFinished"));
        assert!(is_inactive("BreachNotActive"));
        assert!(!is_inactive("Checkpoint"));
    }
}
