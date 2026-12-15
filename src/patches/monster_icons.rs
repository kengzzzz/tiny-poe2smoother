use super::catalog::{PatchId, PatchOptions};
use super::object_icons::{Templates, add_to_own_handlers};
use super::text::{decode_utf16, encode_utf16_bom};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt::Write as _;

/// Spawned only on this client, so the server never has to know it carries a `MinimapIcon`.
pub(super) const MARKER: &str =
    "Metadata/Terrain/Gallows/Leagues/Incursion/Objects/MinimapIcons/IncursionRoomMinimapIcon";
const GUARD: &str = "tps_icon";
pub(super) const MONSTER_PATH: &str = "metadata/monsters/monster.ot";

/// The client handlers the marker code runs from, and the call each one makes. A monster type
/// that writes one of these itself replaces the one in `monster.ot`, so it gets the call too.
const HOOKS: [(&str, &str, &str); 8] = [
    (
        "BaseEvents",
        "on_construction_complete",
        "Call( tps_icon_start );",
    ),
    ("BaseEvents", "on_delete", "Call( tps_icon_clear );"),
    ("Life", "on_death", "Call( tps_icon_clear );"),
    ("Life", "on_spawned_dead", "Call( tps_icon_clear );"),
    ("Life", "on_revive", "Call( tps_icon_start );"),
    ("Positioned", "on_position_set", "Call( tps_icon_move );"),
    ("Positioned", "on_movement_started", "Call( tps_icon_go );"),
    (
        "Positioned",
        "on_movement_finished",
        "Call( tps_icon_stop );",
    ),
];

/// The bit of `HOOKS` this client handler is, or 0.
const _: () = assert!(HOOKS.len() <= u8::BITS as usize);

pub(super) fn monster_hook_bit(component: &str, handler: &str) -> u8 {
    HOOKS
        .iter()
        .position(|&(hook_component, hook_handler, _)| {
            hook_component == component && hook_handler == handler
        })
        .map_or(0, |at| 1 << at)
}

pub(super) fn wants_monster_icons(options: &PatchOptions) -> bool {
    Rarity::ALL
        .into_iter()
        .any(|rarity| options.enabled(PatchId::MonsterIcons, rarity.key()))
}

/// The monster types that write marker handlers themselves, with the bits of `HOOKS` they write.
#[derive(Debug, Default)]
pub(super) struct MonsterPlan {
    files: HashMap<String, u8>,
}

impl MonsterPlan {
    pub(super) fn targets(&self, path: &str) -> bool {
        path.eq_ignore_ascii_case(MONSTER_PATH) || self.files.contains_key(path)
    }
}

pub(super) fn plan_monster_icons(templates: &Templates, options: &PatchOptions) -> MonsterPlan {
    if !wants_monster_icons(options) {
        return MonsterPlan::default();
    }
    MonsterPlan {
        files: templates
            .descendants(MONSTER_PATH)
            .into_iter()
            .filter(|&(_, hooks)| hooks != 0)
            .map(|(path, hooks)| (path.to_string(), hooks))
            .collect(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Rarity {
    Normal,
    Magic,
    Rare,
    Unique,
}

impl Rarity {
    pub const ALL: [Self; 4] = [Self::Normal, Self::Magic, Self::Rare, Self::Unique];

    /// The patch option that turns this rarity on.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Magic => "magic",
            Self::Rare => "rare",
            Self::Unique => "unique",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|rarity| rarity.key() == key)
    }

    const fn stat(self) -> u8 {
        match self {
            Self::Normal => 0,
            Self::Magic => 1,
            Self::Rare => 2,
            Self::Unique => 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IconSize {
    Small,
    Medium,
    Large,
}

impl IconSize {
    pub const ALL: [Self; 3] = [Self::Small, Self::Medium, Self::Large];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Small => "Small",
            Self::Medium => "Medium",
            Self::Large => "Large",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IconColor {
    Red,
    Green,
    Blue,
    Brown,
    White,
    Yellow,
    Cyan,
    Grey,
    Orange,
    Pink,
    Purple,
}

impl IconColor {
    pub const ALL: [Self; 11] = [
        Self::Red,
        Self::Green,
        Self::Blue,
        Self::Brown,
        Self::White,
        Self::Yellow,
        Self::Cyan,
        Self::Grey,
        Self::Orange,
        Self::Pink,
        Self::Purple,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Red => "Red",
            Self::Green => "Green",
            Self::Blue => "Blue",
            Self::Brown => "Brown",
            Self::White => "White",
            Self::Yellow => "Yellow",
            Self::Cyan => "Cyan",
            Self::Grey => "Grey",
            Self::Orange => "Orange",
            Self::Pink => "Pink",
            Self::Purple => "Purple",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IconShape {
    Circle,
    Diamond,
    Hexagon,
    Square,
    Star,
    Triangle,
    Cross,
    Moon,
    Raindrop,
    Kite,
    Pentagon,
    UpsideDownHouse,
}

impl IconShape {
    pub const ALL: [Self; 12] = [
        Self::Circle,
        Self::Diamond,
        Self::Hexagon,
        Self::Square,
        Self::Star,
        Self::Triangle,
        Self::Cross,
        Self::Moon,
        Self::Raindrop,
        Self::Kite,
        Self::Pentagon,
        Self::UpsideDownHouse,
    ];

    /// The name inside the game's icon ids.
    const fn id_name(self) -> &'static str {
        match self {
            Self::Circle => "Circle",
            Self::Diamond => "Diamond",
            Self::Hexagon => "Hexagon",
            Self::Square => "Square",
            Self::Star => "Star",
            Self::Triangle => "Triangle",
            Self::Cross => "Cross",
            Self::Moon => "Moon",
            Self::Raindrop => "Raindrop",
            Self::Kite => "Kite",
            Self::Pentagon => "Pentagon",
            Self::UpsideDownHouse => "UpsideDownHouse",
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::UpsideDownHouse => "Upside-down house",
            other => other.id_name(),
        }
    }
}

/// A loot filter icon. A marker can't use the game's own icons, such as `RareMonsterAlive`
/// or `RitualRune`, because the game only draws those right next to the player.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MarkerIcon {
    pub size: IconSize,
    pub color: IconColor,
    pub shape: IconShape,
}

impl MarkerIcon {
    pub(super) const fn new(size: IconSize, color: IconColor, shape: IconShape) -> Self {
        Self { size, color, shape }
    }

    /// The loot filter row for the chosen size, color and shape.
    pub(super) fn id(self) -> String {
        format!(
            "LootFilter{}{}{}",
            self.size.name(),
            self.color.name(),
            self.shape.id_name()
        )
    }
}

impl Default for MarkerIcon {
    fn default() -> Self {
        Self::new(IconSize::Small, IconColor::White, IconShape::Circle)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MonsterIconStyle {
    pub normal: MarkerIcon,
    pub magic: MarkerIcon,
    pub rare: MarkerIcon,
    pub unique: MarkerIcon,
}

impl MonsterIconStyle {
    pub const DEFAULT: Self = Self {
        normal: MarkerIcon::new(IconSize::Small, IconColor::White, IconShape::Circle),
        magic: MarkerIcon::new(IconSize::Small, IconColor::Blue, IconShape::Circle),
        rare: MarkerIcon::new(IconSize::Large, IconColor::Yellow, IconShape::Star),
        unique: MarkerIcon::new(IconSize::Large, IconColor::Red, IconShape::Star),
    };

    pub const fn get(&self, rarity: Rarity) -> &MarkerIcon {
        match rarity {
            Rarity::Normal => &self.normal,
            Rarity::Magic => &self.magic,
            Rarity::Rare => &self.rare,
            Rarity::Unique => &self.unique,
        }
    }

    pub const fn get_mut(&mut self, rarity: Rarity) -> &mut MarkerIcon {
        match rarity {
            Rarity::Normal => &mut self.normal,
            Rarity::Magic => &mut self.magic,
            Rarity::Rare => &mut self.rare,
            Rarity::Unique => &mut self.unique,
        }
    }
}

impl Default for MonsterIconStyle {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Adds a client script to the shared monster template. Each monster the client loads checks
/// its rarity and spawns a marker that carries the chosen icon, follows the monster, and is
/// deleted when the monster dies or unloads. Monster components stay untouched, because the
/// server streams them in a fixed layout.
pub(super) fn monster_icons(
    path: &str,
    bytes: &[u8],
    options: &PatchOptions,
    style: &MonsterIconStyle,
    plan: Option<&MonsterPlan>,
) -> Result<Vec<u8>> {
    if !wants_monster_icons(options) {
        return Ok(bytes.to_vec());
    }
    let is_root = path.eq_ignore_ascii_case(MONSTER_PATH);
    let hooks = plan.and_then(|plan| plan.files.get(path)).copied();
    if !is_root && hooks.is_none() {
        return Ok(bytes.to_vec());
    }
    let text = decode_utf16(bytes)?;
    if text.contains(GUARD) {
        return Ok(bytes.to_vec());
    }
    if let Some(hooks) = hooks.filter(|_| !is_root) {
        let calls: Vec<_> = HOOKS
            .iter()
            .enumerate()
            .filter(|&(at, _)| hooks & (1 << at) != 0)
            .map(|(_, &hook)| hook)
            .collect();
        return Ok(add_to_own_handlers(&text, &calls)
            .map_or_else(|| bytes.to_vec(), |out| encode_utf16_bom(&out)));
    }
    let enabled = |rarity: Rarity| options.enabled(PatchId::MonsterIcons, rarity.key());
    let block = CLIENT_BLOCK
        .replace("{MARKER}", MARKER)
        .replace("{RARITY_CHECK}", &rarity_check(style, enabled));
    let mut out = text.trim_end_matches(['\r', '\n']).to_string();
    out.push_str("\r\n");
    out.push_str(&block.replace('\n', "\r\n"));
    Ok(encode_utf16_bom(&out))
}

/// Whether `IfStat` compares with `==` or `>=` is unknown, so rarities are tested from the
/// highest down and each lower test runs only in the branch where the higher ones failed.
fn rarity_check(style: &MonsterIconStyle, enabled: impl Fn(Rarity) -> bool) -> String {
    const DEPTH: usize = 5;
    let show = |rarity: Rarity| {
        format!(
            "Call( tps_icon_spawn ); this.tps_icon.SetMinimapIcon( {} ); this.tps_icon.ShowMinimapIcon();",
            style.get(rarity).id()
        )
    };
    let checks = [Rarity::Unique, Rarity::Rare, Rarity::Magic];
    let mut out = String::new();
    for (depth, rarity) in checks.into_iter().enumerate() {
        let indent = "\t".repeat(DEPTH + depth);
        let branch = if enabled(rarity) {
            format!("() {{ {} }}", show(rarity))
        } else {
            "() {}".to_string()
        };
        let _ = write!(
            out,
            "{indent}IfStat( monster_rarity, {}, {branch}, ()\n{indent}{{\n",
            rarity.stat()
        );
    }
    if enabled(Rarity::Normal) {
        let indent = "\t".repeat(DEPTH + checks.len());
        let _ = writeln!(out, "{indent}{}", show(Rarity::Normal));
    }
    for depth in (0..checks.len()).rev() {
        let _ = writeln!(out, "{}}} );", "\t".repeat(DEPTH + depth));
    }
    out
}

const CLIENT_BLOCK: &str = "
client
{
	BaseEvents
	{
		on_construction_complete = { Call( tps_icon_start ); }
		on_delete = { Call( tps_icon_clear ); }
	}

	Life
	{
		on_death = { Call( tps_icon_clear ); }
		on_spawned_dead = { Call( tps_icon_clear ); }
		on_revive = { Call( tps_icon_start ); }
	}

	StateMachine
	{
		define_state = \"tps_icon_moving\"
		define_state = \"tps_icon_follow\"
		on_timer_tps_icon_follow =
		{
			IfState( tps_icon_moving, 1, ()
			{
				IfExists( this.tps_icon, ()
				{
					this.tps_icon.SetLocation( this.GetLocation(), 1 );
					StartStateTimer( tps_icon_follow, 0.05 );
				} );
			} );
		}
	}

	Positioned
	{
		on_position_set = { Call( tps_icon_move ); }
		on_movement_started = { Call( tps_icon_go ); }
		on_movement_finished = { Call( tps_icon_stop ); }
	}

	Functions
	{
		tps_icon_start =
		{
			IfExists( this.owner, () { this.tps_icon_skip = 1; } );
			IfStat( monster_minimap_icon, 0, {}, { this.tps_icon_skip = 1; } );
			IfStat( monster_minimap_icon, 1, { this.tps_icon_skip = 1; }, {} );
			IfExists( this.tps_icon_skip, {}, ()
			{
				IfAlive(
				{
{RARITY_CHECK}				} );
			} );
		}
		tps_icon_spawn =
		{
			IfExists( this.tps_icon, {}, ()
			{
				this.tps_icon = SpawnObject( '{MARKER}' );
				this.tps_icon.SetLocation( this.GetLocation(), 1 );
			} );
		}
		tps_icon_move = { IfExists( this.tps_icon, () { this.tps_icon.SetLocation( this.GetLocation(), 1 ); } ); }
		tps_icon_go =
		{
			SetStateTo( tps_icon_moving, 1 );
			IfExists( this.tps_icon, ()
			{
				this.tps_icon.SetLocation( this.GetLocation(), 1 );
				StartStateTimer( tps_icon_follow, 0.05 );
			} );
		}
		tps_icon_stop =
		{
			Call( tps_icon_move );
			SetStateTo( tps_icon_moving, 0 );
		}
		tps_icon_clear =
		{
			IfExists( this.tps_icon, ()
			{
				this.tps_icon.HideMinimapIcon();
				this.tps_icon.Delete();
				this.tps_icon = null;
			} );
		}
	}
}
";

#[cfg(test)]
mod tests {
    use super::*;

    const MONSTER: &str = "version 3\r\nabstract\r\nextends \"nothing\"\r\n\r\nStats\r\n{\r\n\titem_drop_slots = 1\r\n}\r\n\r\nclient\r\n{\r\n\tRender\r\n\t{\r\n\t}\r\n}\r\n";

    fn options(on: &[Rarity]) -> PatchOptions {
        let mut options = PatchOptions::new();
        for rarity in Rarity::ALL {
            options.set(PatchId::MonsterIcons, rarity.key(), on.contains(&rarity));
        }
        options
    }

    fn patched(on: &[Rarity], style: &MonsterIconStyle) -> String {
        let out = monster_icons(
            MONSTER_PATH,
            &encode_utf16_bom(MONSTER),
            &options(on),
            style,
            None,
        )
        .unwrap();
        assert_eq!(&out[..2], &[0xff, 0xfe]);
        decode_utf16(&out).unwrap()
    }

    #[test]
    fn icon_ids_name_loot_filter_rows() {
        let style = MonsterIconStyle::DEFAULT;
        assert_eq!(style.rare.id(), "LootFilterLargeYellowStar");
        assert_eq!(style.magic.id(), "LootFilterSmallBlueCircle");
        let house = MarkerIcon::new(
            IconSize::Medium,
            IconColor::Grey,
            IconShape::UpsideDownHouse,
        );
        assert_eq!(house.id(), "LootFilterMediumGreyUpsideDownHouse");
        // Every combination was checked against the game's icon table on 2026-12-15.
        let colors: Vec<&str> = IconColor::ALL.iter().map(|color| color.name()).collect();
        assert_eq!(
            colors.join(" "),
            "Red Green Blue Brown White Yellow Cyan Grey Orange Pink Purple"
        );
        let shapes: Vec<&str> = IconShape::ALL.iter().map(|shape| shape.id_name()).collect();
        assert_eq!(
            shapes.join(" "),
            "Circle Diamond Hexagon Square Star Triangle Cross Moon Raindrop Kite Pentagon UpsideDownHouse"
        );
        let sizes: Vec<&str> = IconSize::ALL.iter().map(|size| size.name()).collect();
        assert_eq!(sizes.join(" "), "Small Medium Large");
    }

    #[test]
    fn default_options_mark_rare_and_unique_only() {
        let defaults = PatchOptions::new();
        let on: Vec<Rarity> = Rarity::ALL
            .into_iter()
            .filter(|rarity| defaults.enabled(PatchId::MonsterIcons, rarity.key()))
            .collect();
        assert_eq!(on, [Rarity::Rare, Rarity::Unique]);
    }

    #[test]
    fn appends_one_balanced_client_block_with_crlf() {
        let text = patched(&[Rarity::Rare, Rarity::Unique], &MonsterIconStyle::DEFAULT);
        assert!(text.starts_with(MONSTER.trim_end()));
        assert_eq!(text.matches("\r\nclient\r\n{").count(), 2);
        assert_eq!(text.matches('{').count(), text.matches('}').count());
        assert!(!text.replace("\r\n", "").contains('\n'));
        assert!(text.contains(&format!("SpawnObject( '{MARKER}' )")));
        assert!(text.ends_with("}\r\n"));
        for handler in ["on_delete", "on_death", "on_spawned_dead"] {
            assert!(
                text.contains(&format!("{handler} = {{ Call( tps_icon_clear ); }}")),
                "{handler}"
            );
        }
        let clear = text[text.find("tps_icon_clear =").unwrap()..]
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        assert!(clear.starts_with(
            "tps_icon_clear = { IfExists( this.tps_icon, () { this.tps_icon.HideMinimapIcon(); this.tps_icon.Delete(); this.tps_icon = null; } ); }"
        ));
    }

    #[test]
    fn rarity_tests_run_from_unique_down_and_skip_unchecked_ones() {
        let text = patched(
            &[Rarity::Normal, Rarity::Unique],
            &MonsterIconStyle::DEFAULT,
        );
        let unique = text.find("IfStat( monster_rarity, 3, () { Call( tps_icon_spawn ); this.tps_icon.SetMinimapIcon( LootFilterLargeRedStar );").unwrap();
        let rare = text.find("IfStat( monster_rarity, 2, () {}, ()").unwrap();
        let magic = text.find("IfStat( monster_rarity, 1, () {}, ()").unwrap();
        let normal = text
            .find("SetMinimapIcon( LootFilterSmallWhiteCircle )")
            .unwrap();
        assert!(unique < rare && rare < magic && magic < normal);
        assert!(!text.contains("monster_rarity, 0"));
        assert!(!text.contains("YellowStar"));
    }

    #[test]
    fn existing_icons_are_skipped_whichever_way_ifstat_compares() {
        let text = patched(&[Rarity::Rare], &MonsterIconStyle::DEFAULT);
        assert!(
            text.contains("IfStat( monster_minimap_icon, 0, {}, { this.tps_icon_skip = 1; } );")
        );
        assert!(
            text.contains("IfStat( monster_minimap_icon, 1, { this.tps_icon_skip = 1; }, {} );")
        );
    }

    fn collapsed(text: &str) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// The whole client block for one look, so any change to the script has to be made on
    /// purpose. Rare uses a custom look, magic is off and normal is on.
    #[test]
    fn the_client_block_is_exactly_the_reviewed_script() {
        let mut style = MonsterIconStyle::DEFAULT;
        style.rare = MarkerIcon::new(IconSize::Small, IconColor::Cyan, IconShape::Moon);
        let text = patched(&[Rarity::Normal, Rarity::Rare, Rarity::Unique], &style);
        let client = collapsed(&text[text.find("\r\nclient\r\n{\r\n\tBaseEvents").unwrap()..]);
        let expected = [
            "client {",
            "BaseEvents { on_construction_complete = { Call( tps_icon_start ); } on_delete = { Call( tps_icon_clear ); } }",
            "Life { on_death = { Call( tps_icon_clear ); } on_spawned_dead = { Call( tps_icon_clear ); } on_revive = { Call( tps_icon_start ); } }",
            "StateMachine { define_state = \"tps_icon_moving\" define_state = \"tps_icon_follow\" on_timer_tps_icon_follow = { IfState( tps_icon_moving, 1, () { IfExists( this.tps_icon, () { this.tps_icon.SetLocation( this.GetLocation(), 1 ); StartStateTimer( tps_icon_follow, 0.05 ); } ); } ); } }",
            "Positioned { on_position_set = { Call( tps_icon_move ); } on_movement_started = { Call( tps_icon_go ); } on_movement_finished = { Call( tps_icon_stop ); } }",
            "Functions {",
            "tps_icon_start = { IfExists( this.owner, () { this.tps_icon_skip = 1; } ); IfStat( monster_minimap_icon, 0, {}, { this.tps_icon_skip = 1; } ); IfStat( monster_minimap_icon, 1, { this.tps_icon_skip = 1; }, {} ); IfExists( this.tps_icon_skip, {}, () { IfAlive( {",
            "IfStat( monster_rarity, 3, () { Call( tps_icon_spawn ); this.tps_icon.SetMinimapIcon( LootFilterLargeRedStar ); this.tps_icon.ShowMinimapIcon(); }, () {",
            "IfStat( monster_rarity, 2, () { Call( tps_icon_spawn ); this.tps_icon.SetMinimapIcon( LootFilterSmallCyanMoon ); this.tps_icon.ShowMinimapIcon(); }, () {",
            "IfStat( monster_rarity, 1, () {}, () { Call( tps_icon_spawn ); this.tps_icon.SetMinimapIcon( LootFilterSmallWhiteCircle ); this.tps_icon.ShowMinimapIcon(); } );",
            "} ); } ); } ); } ); }",
            "tps_icon_spawn = { IfExists( this.tps_icon, {}, () { this.tps_icon = SpawnObject( 'Metadata/Terrain/Gallows/Leagues/Incursion/Objects/MinimapIcons/IncursionRoomMinimapIcon' ); this.tps_icon.SetLocation( this.GetLocation(), 1 ); } ); }",
            "tps_icon_move = { IfExists( this.tps_icon, () { this.tps_icon.SetLocation( this.GetLocation(), 1 ); } ); }",
            "tps_icon_go = { SetStateTo( tps_icon_moving, 1 ); IfExists( this.tps_icon, () { this.tps_icon.SetLocation( this.GetLocation(), 1 ); StartStateTimer( tps_icon_follow, 0.05 ); } ); }",
            "tps_icon_stop = { Call( tps_icon_move ); SetStateTo( tps_icon_moving, 0 ); }",
            "tps_icon_clear = { IfExists( this.tps_icon, () { this.tps_icon.HideMinimapIcon(); this.tps_icon.Delete(); this.tps_icon = null; } ); }",
            "} }",
        ]
        .join(" ");
        assert_eq!(client, expected);
    }

    /// A monster type that writes one of these handlers runs its own instead, so it has to
    /// make the same call `monster.ot` makes.
    #[test]
    fn monster_types_make_the_same_calls_as_the_root() {
        let root = collapsed(&patched(&[Rarity::Rare], &MonsterIconStyle::DEFAULT));
        for (component, handler, call) in HOOKS {
            let block = &root[root.find(&format!("{component} {{")).unwrap()..];
            let block = &block[..block.find(" } }").unwrap() + 4];
            assert!(
                block.contains(&format!("{handler} = {{ {call} }}")),
                "{component} {handler}"
            );
        }
        assert_eq!(monster_hook_bit("Life", "on_death"), 1 << 2);
        assert_eq!(monster_hook_bit("Life", "on_revive"), 1 << 4);
        assert_eq!(monster_hook_bit("Life", "on_low_life"), 0);
        assert_eq!(monster_hook_bit("BaseEvents", "on_death"), 0);
    }

    const CHILD: &str = "version 3\r\nextends \"Metadata/Monsters/Monster\"\r\n\r\nLife\r\n{\r\n\ton_death = { ServerOnly(); }\r\n}\r\n\r\nclient\r\n{\r\n\tBaseEvents\r\n\t{\r\n\t\ton_construction_complete = { Foo(); }\r\n\t}\r\n\tLife\r\n\t{\r\n\t\ton_death = \"Bar();\"\r\n\t\ton_revive = { Baz(); }\r\n\t\ton_low_life = { Low(); }\r\n\t}\r\n\tPositioned\r\n\t{\r\n\t\ton_movement_started = { Walk(); }\r\n\t}\r\n}\r\n";

    fn templates() -> Templates {
        Templates::from_texts(&[
            (MONSTER_PATH, MONSTER),
            ("metadata/monsters/child.ot", CHILD),
            (
                "metadata/monsters/grandchild.ot",
                "version 3\nextends \"Metadata/Monsters/Child\"\n\nclient\n{\n\tRender\n\t{\n\t}\n}\n",
            ),
            (
                "metadata/monsters/deep.ot",
                "version 3\nextends \"Metadata/Monsters/Grandchild\"\n\nclient\n{\n\tBaseEvents\n\t{\n\t\ton_delete = { Qux(); }\n\t}\n}\n",
            ),
            (
                "metadata/monsters/serveronly.ot",
                "version 3\nextends \"Metadata/Monsters/Monster\"\n\nLife\n{\n\ton_death = { A(); }\n}\n",
            ),
            (
                "metadata/monsters/bossbase.ot",
                "version 3\nextends \"nothing\"\n\nclient\n{\n\tLife\n\t{\n\t\ton_death = { B(); }\n\t}\n}\n",
            ),
            (
                "metadata/monsters/boss.ot",
                "version 3\nextends \"Metadata/Monsters/Monster\"\nextends \"Metadata/Monsters/BossBase\"\n",
            ),
            (
                "metadata/chests/chest.ot",
                "version 3\nextends \"nothing\"\n\nclient\n{\n\tBaseEvents\n\t{\n\t\ton_delete = { C(); }\n\t}\n}\n",
            ),
        ])
    }

    #[test]
    fn monster_types_that_write_marker_handlers_are_planned() {
        let plan = plan_monster_icons(&templates(), &options(&[Rarity::Rare]));
        let mut files: Vec<(&str, u8)> = plan
            .files
            .iter()
            .map(|(path, &hooks)| (path.as_str(), hooks))
            .collect();
        files.sort_unstable();
        let child = monster_hook_bit("BaseEvents", "on_construction_complete")
            | monster_hook_bit("Life", "on_death")
            | monster_hook_bit("Life", "on_revive")
            | monster_hook_bit("Positioned", "on_movement_started");
        let deep = monster_hook_bit("BaseEvents", "on_delete");
        assert_eq!(
            files,
            [
                ("metadata/monsters/child.ot", child),
                ("metadata/monsters/deep.ot", deep)
            ]
        );
        assert!(plan.targets(MONSTER_PATH));
        assert!(!plan.targets("metadata/monsters/bossbase.ot"));
        assert!(!plan.targets("metadata/chests/chest.ot"));
        assert!(
            plan_monster_icons(&templates(), &options(&[]))
                .files
                .is_empty()
        );
    }

    #[test]
    fn a_monster_type_gets_the_calls_in_the_handlers_it_writes() {
        let plan = plan_monster_icons(&templates(), &options(&[Rarity::Rare]));
        let run = |bytes: &[u8], on: &[Rarity]| {
            monster_icons(
                "metadata/monsters/child.ot",
                bytes,
                &options(on),
                &MonsterIconStyle::DEFAULT,
                Some(&plan),
            )
            .unwrap()
        };
        let input = encode_utf16_bom(CHILD);
        let once = run(&input, &[Rarity::Rare]);
        let text = collapsed(&decode_utf16(&once).unwrap());
        assert!(
            text.contains("on_construction_complete = { Call( tps_icon_start ); Foo(); }"),
            "{text}"
        );
        assert!(
            text.contains("on_death = { Call( tps_icon_clear ); Bar(); }"),
            "{text}"
        );
        assert!(
            text.contains("on_movement_started = { Call( tps_icon_go ); Walk(); }"),
            "{text}"
        );
        assert!(
            text.contains("on_revive = { Call( tps_icon_start ); Baz(); }"),
            "{text}"
        );
        assert!(text.contains("on_low_life = { Low(); }"), "{text}");
        assert!(text.starts_with("version 3 extends \"Metadata/Monsters/Monster\" Life { on_death = { ServerOnly(); } }"), "{text}");
        for missing in [
            "on_delete",
            "on_spawned_dead",
            "on_position_set",
            "on_movement_finished",
            "Functions",
        ] {
            assert!(!text.contains(missing), "{missing} was added: {text}");
        }
        assert_eq!(text.matches("tps_icon").count(), 4);
        assert_eq!(run(&once, &[Rarity::Rare]), once);
        assert_eq!(run(&input, &[]), input);

        let unplanned = monster_icons(
            "metadata/monsters/grandchild.ot",
            &input,
            &options(&[Rarity::Rare]),
            &MonsterIconStyle::DEFAULT,
            Some(&plan),
        )
        .unwrap();
        assert_eq!(unplanned, input);
    }

    #[test]
    fn every_copy_of_a_handler_gets_the_call() {
        let split = "version 3\r\nextends \"Metadata/Monsters/Monster\"\r\n\r\nclient\r\n{\r\n\tBaseEvents\r\n\t{\r\n\t\ton_construction_complete = { A(); }\r\n\t\ton_construction_complete = \"B();\"\r\n\t}\r\n\tLife\r\n\t{\r\n\t\ton_death = { Foo(); }\r\n\t}\r\n}\r\n\r\nclient\r\n{\r\n\tLife\r\n\t{\r\n\t\ton_death = { Bar(); }\r\n\t}\r\n}\r\n";
        let templates = Templates::from_texts(&[
            (MONSTER_PATH, MONSTER),
            ("metadata/monsters/split.ot", split),
        ]);
        let plan = plan_monster_icons(&templates, &options(&[Rarity::Rare]));
        assert!(plan.targets("metadata/monsters/split.ot"));
        let out = monster_icons(
            "metadata/monsters/split.ot",
            &encode_utf16_bom(split),
            &options(&[Rarity::Rare]),
            &MonsterIconStyle::DEFAULT,
            Some(&plan),
        )
        .unwrap();
        let text = collapsed(&decode_utf16(&out).unwrap());
        assert!(
            text.contains("BaseEvents { on_construction_complete = { Call( tps_icon_start ); A(); } on_construction_complete = { Call( tps_icon_start ); B(); } }"),
            "{text}"
        );
        assert!(
            text.contains("on_death = { Call( tps_icon_clear ); Foo(); }"),
            "{text}"
        );
        assert!(
            text.contains("client { Life { on_death = { Call( tps_icon_clear ); Bar(); } } }"),
            "{text}"
        );
        assert_eq!(text.matches("tps_icon").count(), 4);
    }

    /// Another patch may drop a handler after planning. The call goes only where the
    /// handler still is, so no new handler hides an inherited one.
    #[test]
    fn a_handler_gone_by_patch_time_is_not_created() {
        let plan = plan_monster_icons(&templates(), &options(&[Rarity::Rare]));
        let without_death = CHILD.replace("\t\ton_death = \"Bar();\"\r\n", "");
        let out = monster_icons(
            "metadata/monsters/child.ot",
            &encode_utf16_bom(&without_death),
            &options(&[Rarity::Rare]),
            &MonsterIconStyle::DEFAULT,
            Some(&plan),
        )
        .unwrap();
        let text = collapsed(&decode_utf16(&out).unwrap());
        assert!(!text.contains("tps_icon_clear"), "{text}");
        assert!(text.contains("Call( tps_icon_start ); Foo();"));
    }

    #[test]
    fn nothing_checked_or_already_patched_leaves_the_file_alone() {
        let input = encode_utf16_bom(MONSTER);
        let run = |bytes: &[u8], on: &[Rarity]| {
            monster_icons(
                MONSTER_PATH,
                bytes,
                &options(on),
                &MonsterIconStyle::DEFAULT,
                None,
            )
            .unwrap()
        };
        assert_eq!(run(&input, &[]), input);
        let once = run(&input, &Rarity::ALL);
        assert_eq!(run(&once, &Rarity::ALL), once);
    }
}
