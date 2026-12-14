use super::catalog::{PatchId, PatchOptions};
use super::text::{decode_utf16, encode_utf16_bom};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;

/// Spawned only on this client, so the server never has to know it carries a `MinimapIcon`.
const MARKER: &str =
    "Metadata/Terrain/Gallows/Leagues/Incursion/Objects/MinimapIcons/IncursionRoomMinimapIcon";
const GUARD: &str = "tps_icon";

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

    pub const fn has_game_icon(self) -> bool {
        self.game_icon().is_some()
    }

    const fn game_icon(self) -> Option<&'static str> {
        match self {
            Self::Rare => Some("RareMonsterAlive"),
            Self::Unique => Some("UniqueMonsterAlive"),
            Self::Normal | Self::Magic => None,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MonsterIcon {
    /// Use the game's own icon. Only rare and unique monsters have one.
    pub game: bool,
    pub size: IconSize,
    pub color: IconColor,
    pub shape: IconShape,
}

impl MonsterIcon {
    const fn new(size: IconSize, color: IconColor, shape: IconShape) -> Self {
        Self {
            game: false,
            size,
            color,
            shape,
        }
    }

    /// The `MinimapIcons` row id the marker shows.
    fn id(self, rarity: Rarity) -> String {
        if self.game
            && let Some(id) = rarity.game_icon()
        {
            return id.to_string();
        }
        format!(
            "LootFilter{}{}{}",
            self.size.name(),
            self.color.name(),
            self.shape.id_name()
        )
    }
}

impl Default for MonsterIcon {
    fn default() -> Self {
        Self::new(IconSize::Small, IconColor::White, IconShape::Circle)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MonsterIconStyle {
    pub normal: MonsterIcon,
    pub magic: MonsterIcon,
    pub rare: MonsterIcon,
    pub unique: MonsterIcon,
}

impl MonsterIconStyle {
    pub const DEFAULT: Self = Self {
        normal: MonsterIcon::new(IconSize::Small, IconColor::White, IconShape::Circle),
        magic: MonsterIcon::new(IconSize::Small, IconColor::Blue, IconShape::Circle),
        rare: MonsterIcon::new(IconSize::Large, IconColor::Yellow, IconShape::Star),
        unique: MonsterIcon::new(IconSize::Large, IconColor::Red, IconShape::Star),
    };

    pub const fn get(&self, rarity: Rarity) -> &MonsterIcon {
        match rarity {
            Rarity::Normal => &self.normal,
            Rarity::Magic => &self.magic,
            Rarity::Rare => &self.rare,
            Rarity::Unique => &self.unique,
        }
    }

    pub const fn get_mut(&mut self, rarity: Rarity) -> &mut MonsterIcon {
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
    bytes: &[u8],
    options: &PatchOptions,
    style: &MonsterIconStyle,
) -> Result<Vec<u8>> {
    let text = decode_utf16(bytes)?;
    if text.contains(GUARD) {
        return Ok(bytes.to_vec());
    }
    let enabled = |rarity: Rarity| options.enabled(PatchId::MonsterIcons, rarity.key());
    if !Rarity::ALL.into_iter().any(enabled) {
        return Ok(bytes.to_vec());
    }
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
            style.get(rarity).id(rarity)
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
		on_construction_complete =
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
		on_delete = { Call( tps_icon_clear ); }
	}

	Life
	{
		on_death = { Call( tps_icon_clear ); }
		on_spawned_dead = { Call( tps_icon_clear ); }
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
		on_movement_started =
		{
			SetStateTo( tps_icon_moving, 1 );
			IfExists( this.tps_icon, ()
			{
				this.tps_icon.SetLocation( this.GetLocation(), 1 );
				StartStateTimer( tps_icon_follow, 0.05 );
			} );
		}
		on_movement_finished =
		{
			Call( tps_icon_move );
			SetStateTo( tps_icon_moving, 0 );
		}
	}

	Functions
	{
		tps_icon_spawn =
		{
			IfExists( this.tps_icon, {}, ()
			{
				this.tps_icon = SpawnObject( '{MARKER}' );
				this.tps_icon.SetLocation( this.GetLocation(), 1 );
			} );
		}
		tps_icon_move = { IfExists( this.tps_icon, () { this.tps_icon.SetLocation( this.GetLocation(), 1 ); } ); }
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
        let out = monster_icons(&encode_utf16_bom(MONSTER), &options(on), style).unwrap();
        assert_eq!(&out[..2], &[0xff, 0xfe]);
        decode_utf16(&out).unwrap()
    }

    #[test]
    fn icon_ids_name_loot_filter_rows_and_game_rows() {
        let style = MonsterIconStyle::DEFAULT;
        assert_eq!(style.rare.id(Rarity::Rare), "LootFilterLargeYellowStar");
        assert_eq!(style.magic.id(Rarity::Magic), "LootFilterSmallBlueCircle");
        let house = MonsterIcon::new(
            IconSize::Medium,
            IconColor::Grey,
            IconShape::UpsideDownHouse,
        );
        assert_eq!(
            house.id(Rarity::Normal),
            "LootFilterMediumGreyUpsideDownHouse"
        );

        let game = MonsterIcon {
            game: true,
            ..style.unique
        };
        assert_eq!(game.id(Rarity::Unique), "UniqueMonsterAlive");
        assert_eq!(game.id(Rarity::Rare), "RareMonsterAlive");
        // Normal and magic monsters have no game icon to fall back on.
        assert_eq!(game.id(Rarity::Normal), "LootFilterLargeRedStar");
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

    #[test]
    fn game_icon_choice_writes_the_game_row() {
        let mut style = MonsterIconStyle::DEFAULT;
        style.unique.game = true;
        let text = patched(&[Rarity::Unique], &style);
        assert!(text.contains("SetMinimapIcon( UniqueMonsterAlive )"));
    }

    #[test]
    fn nothing_checked_or_already_patched_leaves_the_file_alone() {
        let input = encode_utf16_bom(MONSTER);
        let none = monster_icons(&input, &options(&[]), &MonsterIconStyle::DEFAULT).unwrap();
        assert_eq!(none, input);

        let once =
            monster_icons(&input, &options(&Rarity::ALL), &MonsterIconStyle::DEFAULT).unwrap();
        let twice =
            monster_icons(&once, &options(&Rarity::ALL), &MonsterIconStyle::DEFAULT).unwrap();
        assert_eq!(once, twice);
    }
}
