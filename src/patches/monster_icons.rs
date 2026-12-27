use super::catalog::{PatchId, PatchOptions, patch_info};
use super::object_icons::{Templates, add_to_own_handlers};
use super::text::{decode_utf16, encode_utf16_bom};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt::Write as _;

/// Spawned only on this client, so the server never has to know it carries a `MinimapIcon`.
pub(super) const MARKER: &str =
    "Metadata/Terrain/Gallows/Leagues/Incursion/Objects/MinimapIcons/IncursionRoomMinimapIcon";
const GUARDS: [&str; 2] = ["tps_icon", "tps_corpse"];
pub(super) const MONSTER_PATH: &str = "metadata/monsters/monster.ot";
const HIDE: &str = "Call( tps_corpse_hide );";
const SHOW: &str = "Call( tps_corpse_show );";
/// The game also mixes these into monster types at run time, so their own corpse handlers may
/// run in place of the ones in `monster.ot`.
const REVIVE_MIXINS: [&str; 4] = [
    "metadata/monsters/vaalconstructs/vaalconstructrevivebase.ot",
    "metadata/monsters/leagueabyss/abyssmonsterbase.ot",
    "metadata/monsters/necromancerremakebook/znecromancerrevivebase.ot",
    "metadata/monsters/leagueexpeditionnew/expedition2/expedition2monsteraddon.ot",
];

struct Hook {
    component: &'static str,
    handler: &'static str,
    icon: &'static str,
    corpse: &'static str,
}

const fn hook(
    component: &'static str,
    handler: &'static str,
    icon: &'static str,
    corpse: &'static str,
) -> Hook {
    Hook {
        component,
        handler,
        icon,
        corpse,
    }
}

/// The client handlers the scripts run from, and the call each script makes there. A monster
/// type that writes one of these itself replaces the one in `monster.ot`, so it gets the calls too.
const HOOKS: [Hook; 9] = [
    hook(
        "BaseEvents",
        "on_construction_complete",
        "Call( tps_icon_start );",
        "",
    ),
    hook("BaseEvents", "on_delete", "Call( tps_icon_clear );", ""),
    hook("Life", "on_death", "Call( tps_icon_clear );", HIDE),
    hook("Life", "on_spawned_dead", "Call( tps_icon_clear );", HIDE),
    hook("Life", "on_revive", "Call( tps_icon_start );", SHOW),
    hook(
        "Positioned",
        "on_position_set",
        "Call( tps_icon_move );",
        "",
    ),
    hook(
        "Positioned",
        "on_movement_started",
        "Call( tps_icon_go );",
        "",
    ),
    hook(
        "Positioned",
        "on_movement_finished",
        "Call( tps_icon_stop );",
        "",
    ),
    hook("Actor", "on_start_Revive", "", SHOW),
];

const _: () = assert!(HOOKS.len() <= u16::BITS as usize);

/// The bit of `HOOKS` this client handler is, or 0.
pub(super) fn monster_hook_bit(component: &str, handler: &str) -> u16 {
    HOOKS
        .iter()
        .position(|hook| hook.component == component && hook.handler == handler)
        .map_or(0, |at| 1 << at)
}

fn wants_monster_icons(options: &PatchOptions) -> bool {
    Rarity::ALL
        .into_iter()
        .any(|rarity| options.enabled(PatchId::MonsterIcons, rarity.key()))
}

/// The monster scripts to write. Both share the handlers, so one transform writes both.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct MonsterScripts {
    pub(super) icons: bool,
    pub(super) corpses: bool,
}

impl MonsterScripts {
    pub(super) fn selected(patches: &[PatchId], options: &PatchOptions) -> Self {
        Self {
            icons: patches.contains(&PatchId::MonsterIcons) && wants_monster_icons(options),
            corpses: patches.contains(&PatchId::Corpses),
        }
    }

    pub(super) const fn any(self) -> bool {
        self.icons || self.corpses
    }

    const fn calling(self, hook: &Hook) -> Self {
        Self {
            icons: self.icons && !hook.icon.is_empty(),
            corpses: self.corpses && !hook.corpse.is_empty(),
        }
    }

    fn using(self, component: &str) -> Self {
        HOOKS
            .iter()
            .filter(|hook| hook.component == component)
            .map(|hook| self.calling(hook))
            .fold(Self::default(), |users, calling| Self {
                icons: users.icons || calling.icons,
                corpses: users.corpses || calling.corpses,
            })
    }

    /// Every call the scripts make from `hook`, icons first.
    fn line(self, hook: &Hook) -> Option<String> {
        let mut line = String::new();
        for (on, call) in [(self.icons, hook.icon), (self.corpses, hook.corpse)] {
            if on && !call.is_empty() {
                if !line.is_empty() {
                    line.push(' ');
                }
                line.push_str(call);
            }
        }
        (!line.is_empty()).then_some(line)
    }

    fn unsupported(self) -> String {
        let titles: Vec<String> = [
            (self.icons, PatchId::MonsterIcons),
            (self.corpses, PatchId::Corpses),
        ]
        .into_iter()
        .filter(|&(on, _)| on)
        .map(|(_, id)| format!("\"{}\"", patch_info(id).title))
        .collect();
        format!(
            "This game version is not supported yet. Turn off {} or wait for a tiny-poe2smoother update",
            titles.join(" and ")
        )
    }
}

#[derive(Debug, Default)]
pub(super) struct MonsterPlan {
    scripts: MonsterScripts,
    /// The calls of each `HOOKS` row, `None` where no chosen script uses it.
    lines: [Option<String>; HOOKS.len()],
    /// Monster types that write handlers themselves, with a bit per `HOOKS` row.
    files: HashMap<String, u16>,
    /// Revive mixins, with a bit per `HOOKS` row that gets a corpse call.
    mixins: Vec<(String, u16)>,
}

impl MonsterPlan {
    pub(super) fn targets(&self, path: &str) -> bool {
        path.eq_ignore_ascii_case(MONSTER_PATH)
            || self.files.contains_key(path)
            || self.mixin_hooks(path).is_some()
    }

    fn mixin_hooks(&self, path: &str) -> Option<u16> {
        self.mixins
            .iter()
            .find(|(mixin, _)| mixin.eq_ignore_ascii_case(path))
            .map(|&(_, hooks)| hooks)
    }
}

pub(super) fn plan_monster_scripts(
    templates: &Templates,
    scripts: MonsterScripts,
) -> Result<MonsterPlan> {
    if !scripts.any() {
        return Ok(MonsterPlan::default());
    }
    let Some(shared) = templates.shared_components(MONSTER_PATH) else {
        bail!(
            "{MONSTER_PATH} is missing or could not be read.\n{}",
            scripts.unsupported()
        );
    };
    let lines = HOOKS.each_ref().map(|hook| scripts.line(hook));
    let used = HOOKS
        .iter()
        .zip(&lines)
        .filter(|(_, line)| line.is_some())
        .map(|(hook, _)| (hook.component, scripts.using(hook.component)));
    // A client block can only set up a component the shared part declares.
    for (component, users) in used.chain([("Functions", scripts)]) {
        if !shared.iter().any(|declared| declared == component) {
            bail!(
                "{MONSTER_PATH} no longer declares {component}.\n{}",
                users.unsupported()
            );
        }
    }
    let root_hooks = templates
        .monster_hooks(MONSTER_PATH)
        .map_or(0, |(_, hooks)| hooks);
    for (at, (hook, line)) in HOOKS.iter().zip(&lines).enumerate() {
        if line.is_some() && root_hooks & (1 << at) != 0 {
            bail!(
                "{MONSTER_PATH} already has a client {} {} handler.\n{}",
                hook.component,
                hook.handler,
                scripts.calling(hook).unsupported()
            );
        }
    }
    let mut mixins = Vec::new();
    if scripts.corpses {
        let revive = monster_hook_bit("Life", "on_revive");
        let corpse_hooks = HOOKS
            .iter()
            .enumerate()
            .filter(|(_, hook)| !hook.corpse.is_empty())
            .fold(0u16, |mask, (at, _)| mask | 1 << at);
        for mixin in REVIVE_MIXINS {
            match templates.monster_hooks(mixin) {
                Some((path, hooks)) if hooks & revive != 0 => {
                    mixins.push((path.to_string(), hooks & corpse_hooks));
                }
                _ => bail!(
                    "{mixin} is missing, could not be read or has no client on_revive.\n{}",
                    MonsterScripts {
                        icons: false,
                        ..scripts
                    }
                    .unsupported()
                ),
            }
        }
    }
    let mask = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.is_some())
        .fold(0u16, |mask, (at, _)| mask | 1 << at);
    Ok(MonsterPlan {
        scripts,
        files: templates
            .descendants(MONSTER_PATH)
            .into_iter()
            .map(|(path, hooks)| (path, hooks & mask))
            .filter(|&(_, hooks)| hooks != 0)
            .map(|(path, hooks)| (path.to_string(), hooks))
            .collect(),
        mixins,
        lines,
    })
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

    pub const fn rgb(self) -> [u8; 3] {
        match self {
            Self::Red => [239, 68, 68],
            Self::Green => [34, 197, 94],
            Self::Blue => [59, 130, 246],
            Self::Brown => [161, 98, 7],
            Self::White => [248, 250, 252],
            Self::Yellow => [250, 204, 21],
            Self::Cyan => [34, 211, 238],
            Self::Grey => [156, 163, 175],
            Self::Orange => [249, 115, 22],
            Self::Pink => [244, 114, 182],
            Self::Purple => [168, 85, 247],
        }
    }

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

/// Monster components stay untouched, because the server streams them in a fixed layout.
pub(super) fn monster_scripts(
    path: &str,
    bytes: &[u8],
    options: &PatchOptions,
    style: &MonsterIconStyle,
    plan: &MonsterPlan,
) -> Result<Vec<u8>> {
    let scripts = plan.scripts;
    let is_root = path.eq_ignore_ascii_case(MONSTER_PATH);
    let hooks = plan.files.get(path).copied();
    let mixin_hooks = plan.mixin_hooks(path);
    if !scripts.any() || (!is_root && hooks.is_none() && mixin_hooks.is_none()) {
        return Ok(bytes.to_vec());
    }
    let text = decode_utf16(bytes)?;
    if let Some(guard) = GUARDS.into_iter().find(|guard| text.contains(guard)) {
        bail!(
            "{path} already has {guard} scripts.\n{}",
            scripts.unsupported()
        );
    }
    if is_root {
        let mut out = text.trim_end_matches(['\r', '\n']).to_string();
        out.push_str("\r\n");
        out.push_str(&client_block(plan, options, style).replace('\n', "\r\n"));
        return Ok(encode_utf16_bom(&out));
    }
    let calls: Vec<(&str, &str, &str)> = match hooks {
        Some(hooks) => HOOKS
            .iter()
            .zip(&plan.lines)
            .enumerate()
            .filter(|&(at, _)| hooks & (1 << at) != 0)
            .filter_map(|(_, (hook, line))| Some((hook.component, hook.handler, line.as_deref()?)))
            .collect(),
        // A mixin gets only the corpse calls, as 0.10.0 gave it no icon calls.
        None => {
            let hooks = mixin_hooks.unwrap_or(0);
            HOOKS
                .iter()
                .enumerate()
                .filter(|&(at, _)| hooks & (1 << at) != 0)
                .map(|(_, hook)| (hook.component, hook.handler, hook.corpse))
                .collect()
        }
    };
    match add_to_own_handlers(&text, &calls) {
        Some((out, found_all)) if found_all || !scripts.corpses => Ok(encode_utf16_bom(&out)),
        None if !scripts.corpses => Ok(bytes.to_vec()),
        // A revive handler without the show call would keep a living monster hidden.
        _ => bail!(
            "could not add the monster scripts to {path}.\n{}",
            scripts.unsupported()
        ),
    }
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

/// The client block added to `monster.ot`. Its parts keep the order the 0.10.0 block had.
fn client_block(plan: &MonsterPlan, options: &PatchOptions, style: &MonsterIconStyle) -> String {
    let scripts = plan.scripts;
    let handlers = |component: &str| {
        let mut body = String::new();
        for (hook, line) in HOOKS.iter().zip(&plan.lines) {
            if hook.component == component
                && let Some(line) = line
            {
                let _ = writeln!(body, "\t\t{} = {{ {line} }}", hook.handler);
            }
        }
        (!body.is_empty()).then(|| format!("\t{component}\n\t{{\n{body}\t}}\n"))
    };
    let mut functions = String::new();
    if scripts.icons {
        let enabled = |rarity: Rarity| options.enabled(PatchId::MonsterIcons, rarity.key());
        functions.push_str(
            &ICON_FUNCTIONS
                .replace("{MARKER}", MARKER)
                .replace("{RARITY_CHECK}", &rarity_check(style, enabled)),
        );
    }
    if scripts.corpses {
        functions.push_str(CORPSE_FUNCTIONS);
    }
    let blocks: Vec<String> = [
        handlers("BaseEvents"),
        handlers("Life"),
        scripts.icons.then(|| ICON_STATE.to_string()),
        handlers("Positioned"),
        handlers("Actor"),
        Some(format!("\tFunctions\n\t{{\n{functions}\t}}\n")),
    ]
    .into_iter()
    .flatten()
    .collect();
    format!("\nclient\n{{\n{}}}\n", blocks.join("\n"))
}

const ICON_STATE: &str = "	StateMachine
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
";

const ICON_FUNCTIONS: &str = "		tps_icon_start =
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
";

/// Unique is the highest rarity and the minion stat is 0 or 1, so both tests hold whichever
/// way `IfStat` compares.
const CORPSE_FUNCTIONS: &str = "		tps_corpse_hide =
		{
			IfExists( this.tps_corpse_hidden, {}, ()
			{
				IfExists( this.owner, {}, ()
				{
					IfStat( is_player_minion, 1, () {}, ()
					{
						IfStat( monster_rarity, 3, () {}, ()
						{
							this.tps_corpse_hidden = 1;
							DisableRendering();
							Delay( 1.0, { IfExists( this.tps_corpse_hidden, () { DisableRendering(); } ); } );
						} );
					} );
				} );
			} );
		}
		tps_corpse_show =
		{
			IfExists( this.tps_corpse_hidden, ()
			{
				this.tps_corpse_hidden = null;
				EnableRendering();
			} );
		}
";

#[cfg(test)]
mod tests {
    use super::*;

    /// The 0.10.0 block, frozen so icons-only output can be compared byte for byte.
    const CLIENT_BLOCK_0_10_0: &str = "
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

    const MONSTER: &str = "version 3\r\nabstract\r\nextends \"nothing\"\r\n\r\nStats\r\n{\r\n\titem_drop_slots = 1\r\n}\r\n\r\nPositioned\r\n{\r\n\tteam = 0\r\n}\r\n\r\nBaseEvents\r\n{\r\n\tserver_only = true\r\n}\r\n\r\nLife {}\r\n\r\nActor\r\n{\r\n\tbasic_action = \"Move\"\r\n}\r\n\r\nFunctions {}\r\n\r\nclient\r\n{\r\n\tRender\r\n\t{\r\n\t}\r\n}\r\n";

    const ICONS: MonsterScripts = MonsterScripts {
        icons: true,
        corpses: false,
    };
    const CORPSES: MonsterScripts = MonsterScripts {
        icons: false,
        corpses: true,
    };
    const BOTH: MonsterScripts = MonsterScripts {
        icons: true,
        corpses: true,
    };

    const CHILD: &str = "version 3\r\nextends \"Metadata/Monsters/Monster\"\r\n\r\nLife\r\n{\r\n\ton_death = { ServerOnly(); }\r\n}\r\n\r\nclient\r\n{\r\n\tBaseEvents\r\n\t{\r\n\t\ton_construction_complete = { Foo(); }\r\n\t}\r\n\tLife\r\n\t{\r\n\t\ton_death = \"Bar();\"\r\n\t\ton_revive = { Baz(); }\r\n\t\ton_low_life = { Low(); }\r\n\t}\r\n\tPositioned\r\n\t{\r\n\t\ton_movement_started = { Walk(); }\r\n\t}\r\n}\r\n";
    const GHOUL: &str = "version 3\r\nextends \"Metadata/Monsters/Monster\"\r\n\r\nclient\r\n{\r\n\tActor\r\n\t{\r\n\t\ton_start_Revive = { Rise(); }\r\n\t}\r\n}\r\n";
    const ABYSS: &str = "version 3\r\nabstract\r\nextends \"nothing\"\r\n\r\nclient\r\n{\r\n\tLife\r\n\t{\r\n\t\ton_death = { Fade(); }\r\n\t\ton_revive =\r\n\t\t{\r\n\t\t\tUnfade();\r\n\t\t}\r\n\t}\r\n}\r\n";
    const MIXIN: &str = "version 3\nabstract\nextends \"nothing\"\n\nclient\n{\n\tLife\n\t{\n\t\ton_revive = { Glow(); }\n\t}\n}\n";
    const EXPEDITION: &str = "version 3\r\nabstract\r\nextends \"nothing\"\r\n\r\nclient\r\n{\r\n\tLife\r\n\t{\r\n\t\ton_death = { Fade(); }\r\n\t\ton_spawned_dead = \"Off();\"\r\n\t\ton_revive = { Unfade(); }\r\n\t}\r\n\tActor\r\n\t{\r\n\t\ton_start_Revive = { Rise(); }\r\n\t\ton_end_or_destroy_Revive = { Stop(); }\r\n\t}\r\n}\r\n";

    fn options(on: &[Rarity]) -> PatchOptions {
        let mut options = PatchOptions::new();
        for rarity in Rarity::ALL {
            options.set(PatchId::MonsterIcons, rarity.key(), on.contains(&rarity));
        }
        options
    }

    fn files() -> Vec<(&'static str, &'static str)> {
        vec![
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
            ("metadata/monsters/ghoul.ot", GHOUL),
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
            (REVIVE_MIXINS[0], MIXIN),
            (REVIVE_MIXINS[1], ABYSS),
            (REVIVE_MIXINS[2], MIXIN),
            (REVIVE_MIXINS[3], EXPEDITION),
        ]
    }

    fn templates() -> Templates {
        Templates::from_texts(&files())
    }

    fn plan(scripts: MonsterScripts) -> MonsterPlan {
        plan_monster_scripts(&templates(), scripts).unwrap()
    }

    fn run(
        path: &str,
        bytes: &[u8],
        on: &[Rarity],
        style: &MonsterIconStyle,
        plan: &MonsterPlan,
    ) -> Result<Vec<u8>> {
        monster_scripts(path, bytes, &options(on), style, plan)
    }

    fn text(bytes: &[u8]) -> String {
        assert_eq!(&bytes[..2], &[0xff, 0xfe]);
        decode_utf16(bytes).unwrap()
    }

    fn patched_with(scripts: MonsterScripts, on: &[Rarity], style: &MonsterIconStyle) -> String {
        let out = run(
            MONSTER_PATH,
            &encode_utf16_bom(MONSTER),
            on,
            style,
            &plan(scripts),
        )
        .unwrap();
        text(&out)
    }

    fn patched(on: &[Rarity], style: &MonsterIconStyle) -> String {
        patched_with(ICONS, on, style)
    }

    fn appended(text: &str) -> &str {
        &text[MONSTER.trim_end().len()..]
    }

    fn collapsed(text: &str) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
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

    /// Rarity options are on by default even with the row off, so they never pick a script alone.
    #[test]
    fn each_script_needs_its_own_patch() {
        let selected =
            |patches: &[PatchId], on: &[Rarity]| MonsterScripts::selected(patches, &options(on));
        assert_eq!(selected(&[], &Rarity::ALL), MonsterScripts::default());
        assert_eq!(selected(&[PatchId::Corpses], &Rarity::ALL), CORPSES);
        assert_eq!(selected(&[PatchId::MonsterIcons], &[Rarity::Rare]), ICONS);
        assert_eq!(
            selected(&[PatchId::MonsterIcons], &[]),
            MonsterScripts::default()
        );
        assert_eq!(
            selected(&[PatchId::Corpses, PatchId::MonsterIcons], &[]),
            CORPSES
        );
        assert_eq!(
            selected(
                &[PatchId::Corpses, PatchId::MonsterIcons],
                &[Rarity::Unique]
            ),
            BOTH
        );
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

    #[test]
    fn icons_only_output_is_the_0_10_0_bytes() {
        let mut custom = MonsterIconStyle::DEFAULT;
        custom.rare = MarkerIcon::new(IconSize::Small, IconColor::Cyan, IconShape::Moon);
        custom.normal = MarkerIcon::new(
            IconSize::Medium,
            IconColor::Grey,
            IconShape::UpsideDownHouse,
        );
        let plan = plan(ICONS);
        for (on, style) in [
            (
                &[Rarity::Rare, Rarity::Unique][..],
                MonsterIconStyle::DEFAULT,
            ),
            (&Rarity::ALL, MonsterIconStyle::DEFAULT),
            (&[Rarity::Normal, Rarity::Magic], custom),
            (&[Rarity::Normal, Rarity::Rare, Rarity::Unique], custom),
        ] {
            let block = CLIENT_BLOCK_0_10_0.replace("{MARKER}", MARKER).replace(
                "{RARITY_CHECK}",
                &rarity_check(&style, |rarity| on.contains(&rarity)),
            );
            let mut expected = MONSTER.trim_end_matches(['\r', '\n']).to_string();
            expected.push_str("\r\n");
            expected.push_str(&block.replace('\n', "\r\n"));
            let out = run(MONSTER_PATH, &encode_utf16_bom(MONSTER), on, &style, &plan).unwrap();
            assert_eq!(out, encode_utf16_bom(&expected), "{on:?}");
        }
        let lines: Vec<Option<&str>> = plan.lines.iter().map(Option::as_deref).collect();
        assert_eq!(
            lines,
            [
                Some("Call( tps_icon_start );"),
                Some("Call( tps_icon_clear );"),
                Some("Call( tps_icon_clear );"),
                Some("Call( tps_icon_clear );"),
                Some("Call( tps_icon_start );"),
                Some("Call( tps_icon_move );"),
                Some("Call( tps_icon_go );"),
                Some("Call( tps_icon_stop );"),
                None,
            ]
        );
    }

    /// A monster type that writes one of these handlers runs its own instead, so it has to
    /// make the same calls `monster.ot` makes.
    #[test]
    fn monster_types_make_the_same_calls_as_the_root() {
        for scripts in [ICONS, CORPSES, BOTH] {
            let root = collapsed(appended(&patched_with(
                scripts,
                &[Rarity::Rare],
                &MonsterIconStyle::DEFAULT,
            )));
            for (hook, line) in HOOKS.iter().zip(&plan(scripts).lines) {
                let block = root.find(&format!("{} {{", hook.component)).map(|at| {
                    let block = &root[at..];
                    &block[..block.find(" } }").unwrap() + 4]
                });
                match line {
                    Some(line) => assert!(
                        block.is_some_and(
                            |block| block.contains(&format!("{} = {{ {line} }}", hook.handler))
                        ),
                        "{scripts:?} {} {}: {root}",
                        hook.component,
                        hook.handler
                    ),
                    None => assert!(
                        block.is_none_or(|block| !block.contains(hook.handler)),
                        "{scripts:?} {}",
                        hook.handler
                    ),
                }
            }
        }
        assert_eq!(monster_hook_bit("Life", "on_death"), 1 << 2);
        assert_eq!(monster_hook_bit("Life", "on_revive"), 1 << 4);
        assert_eq!(monster_hook_bit("Actor", "on_start_Revive"), 1 << 8);
        assert_eq!(monster_hook_bit("Life", "on_low_life"), 0);
        assert_eq!(monster_hook_bit("BaseEvents", "on_death"), 0);
    }

    #[test]
    fn corpses_alone_append_only_the_reviewed_corpse_script() {
        let text = patched_with(CORPSES, &Rarity::ALL, &MonsterIconStyle::DEFAULT);
        let block = appended(&text);
        assert_eq!(
            collapsed(block),
            [
                "client {",
                "Life { on_death = { Call( tps_corpse_hide ); } on_spawned_dead = { Call( tps_corpse_hide ); } on_revive = { Call( tps_corpse_show ); } }",
                "Actor { on_start_Revive = { Call( tps_corpse_show ); } }",
                "Functions {",
                "tps_corpse_hide = { IfExists( this.tps_corpse_hidden, {}, () { IfExists( this.owner, {}, () { IfStat( is_player_minion, 1, () {}, () { IfStat( monster_rarity, 3, () {}, () { this.tps_corpse_hidden = 1; DisableRendering(); Delay( 1.0, { IfExists( this.tps_corpse_hidden, () { DisableRendering(); } ); } ); } ); } ); } ); } ); }",
                "tps_corpse_show = { IfExists( this.tps_corpse_hidden, () { this.tps_corpse_hidden = null; EnableRendering(); } ); }",
                "} }",
            ]
            .join(" ")
        );
        assert!(block.starts_with("\r\n\r\nclient\r\n{\r\n\tLife\r\n"));
        assert!(block.ends_with("\t}\r\n}\r\n"));
        assert!(!block.replace("\r\n", "").contains('\n'));
        assert_eq!(block.matches('{').count(), block.matches('}').count());
        assert_eq!(Rarity::Unique.stat(), 3);
        for missing in [
            "tps_icon",
            "StateMachine",
            "Positioned",
            "BaseEvents",
            "SpawnObject",
            "RemoveEffects",
        ] {
            assert!(!block.contains(missing), "{missing}");
        }
    }

    #[test]
    fn both_scripts_share_one_block() {
        let icons = patched_with(ICONS, &[Rarity::Rare], &MonsterIconStyle::DEFAULT);
        let both = patched_with(BOTH, &[Rarity::Rare], &MonsterIconStyle::DEFAULT);
        let mut expected = icons
            .replace(
                "on_death = { Call( tps_icon_clear ); }",
                "on_death = { Call( tps_icon_clear ); Call( tps_corpse_hide ); }",
            )
            .replace(
                "on_spawned_dead = { Call( tps_icon_clear ); }",
                "on_spawned_dead = { Call( tps_icon_clear ); Call( tps_corpse_hide ); }",
            )
            .replace(
                "on_revive = { Call( tps_icon_start ); }",
                "on_revive = { Call( tps_icon_start ); Call( tps_corpse_show ); }",
            )
            .replace(
                "\t}\r\n\r\n\tFunctions\r\n",
                "\t}\r\n\r\n\tActor\r\n\t{\r\n\t\ton_start_Revive = { Call( tps_corpse_show ); }\r\n\t}\r\n\r\n\tFunctions\r\n",
            );
        let tail = "\t}\r\n}\r\n";
        expected.truncate(expected.len() - tail.len());
        expected.push_str(&CORPSE_FUNCTIONS.replace('\n', "\r\n"));
        expected.push_str(tail);
        assert_eq!(both, expected);
        assert_eq!(both.matches("\r\nclient\r\n{").count(), 2);
        assert_eq!(both.matches("tps_corpse_hide =").count(), 1);
    }

    #[test]
    fn monster_types_that_write_script_handlers_are_planned() {
        let sorted = |plan: &MonsterPlan| {
            let mut files: Vec<(String, u16)> = plan
                .files
                .iter()
                .map(|(path, &hooks)| (path.clone(), hooks))
                .collect();
            files.sort_unstable();
            files
        };
        let bit = monster_hook_bit;
        let death_revive = bit("Life", "on_death") | bit("Life", "on_revive");
        let icon_child = death_revive
            | bit("BaseEvents", "on_construction_complete")
            | bit("Positioned", "on_movement_started");
        let deep = bit("BaseEvents", "on_delete");
        let ghoul = bit("Actor", "on_start_Revive");
        let child = |hooks| ("metadata/monsters/child.ot".to_string(), hooks);
        let deep = ("metadata/monsters/deep.ot".to_string(), deep);
        let ghoul = ("metadata/monsters/ghoul.ot".to_string(), ghoul);
        assert_eq!(sorted(&plan(ICONS)), [child(icon_child), deep.clone()]);
        assert_eq!(sorted(&plan(CORPSES)), [child(death_revive), ghoul.clone()]);
        assert_eq!(sorted(&plan(BOTH)), [child(icon_child), deep, ghoul]);
        let revive = bit("Life", "on_revive");
        let mixins = [
            revive,
            bit("Life", "on_death") | revive,
            revive,
            bit("Life", "on_death")
                | bit("Life", "on_spawned_dead")
                | revive
                | bit("Actor", "on_start_Revive"),
        ];
        for scripts in [ICONS, CORPSES, BOTH] {
            let plan = plan(scripts);
            assert!(plan.targets(MONSTER_PATH));
            assert!(!plan.targets("metadata/monsters/bossbase.ot"));
            assert!(!plan.targets("metadata/chests/chest.ot"));
            for (mixin, hooks) in REVIVE_MIXINS.into_iter().zip(mixins) {
                assert_eq!(plan.targets(mixin), scripts.corpses, "{mixin}");
                assert_eq!(
                    plan.mixin_hooks(mixin),
                    scripts.corpses.then_some(hooks),
                    "{mixin}"
                );
            }
        }
        let none = plan_monster_scripts(&Templates::default(), MonsterScripts::default()).unwrap();
        assert!(none.files.is_empty() && none.mixins.is_empty());
    }

    #[test]
    fn a_monster_type_gets_the_calls_in_the_handlers_it_writes() {
        let input = encode_utf16_bom(CHILD);
        let child = |scripts| {
            let out = run(
                "metadata/monsters/child.ot",
                &input,
                &[Rarity::Rare],
                &MonsterIconStyle::DEFAULT,
                &plan(scripts),
            )
            .unwrap();
            (collapsed(&text(&out)), out)
        };

        let (icons, once) = child(ICONS);
        for expected in [
            "on_construction_complete = { Call( tps_icon_start ); Foo(); }",
            "on_death = { Call( tps_icon_clear ); Bar(); }",
            "on_movement_started = { Call( tps_icon_go ); Walk(); }",
            "on_revive = { Call( tps_icon_start ); Baz(); }",
            "on_low_life = { Low(); }",
        ] {
            assert!(icons.contains(expected), "{expected}: {icons}");
        }
        assert!(icons.starts_with("version 3 extends \"Metadata/Monsters/Monster\" Life { on_death = { ServerOnly(); } }"), "{icons}");
        for missing in [
            "on_delete",
            "on_spawned_dead",
            "on_position_set",
            "on_movement_finished",
            "on_start_Revive",
            "Functions",
        ] {
            assert!(!icons.contains(missing), "{missing} was added: {icons}");
        }
        assert_eq!(icons.matches("tps_icon").count(), 4);
        let again = run(
            "metadata/monsters/child.ot",
            &once,
            &[Rarity::Rare],
            &MonsterIconStyle::DEFAULT,
            &plan(ICONS),
        )
        .unwrap_err();
        assert!(
            again.to_string().contains("already has tps_icon"),
            "{again}"
        );

        let (both, _) = child(BOTH);
        for expected in [
            "on_construction_complete = { Call( tps_icon_start ); Foo(); }",
            "on_death = { Call( tps_icon_clear ); Call( tps_corpse_hide ); Bar(); }",
            "on_revive = { Call( tps_icon_start ); Call( tps_corpse_show ); Baz(); }",
            "on_movement_started = { Call( tps_icon_go ); Walk(); }",
        ] {
            assert!(both.contains(expected), "{expected}: {both}");
        }

        let (corpses, _) = child(CORPSES);
        for expected in [
            "on_construction_complete = { Foo(); }",
            "on_death = { Call( tps_corpse_hide ); Bar(); }",
            "on_revive = { Call( tps_corpse_show ); Baz(); }",
            "on_movement_started = { Walk(); }",
        ] {
            assert!(corpses.contains(expected), "{expected}: {corpses}");
        }
        assert!(!corpses.contains("tps_icon"), "{corpses}");
        assert!(!corpses.contains("on_start_Revive"), "{corpses}");

        for scripts in [ICONS, CORPSES, BOTH] {
            let unplanned = run(
                "metadata/monsters/grandchild.ot",
                &input,
                &[Rarity::Rare],
                &MonsterIconStyle::DEFAULT,
                &plan(scripts),
            )
            .unwrap();
            assert_eq!(unplanned, input);
        }
    }

    #[test]
    fn a_type_with_its_own_revive_start_gets_the_show_call() {
        let input = encode_utf16_bom(GHOUL);
        let ghoul = |scripts| {
            run(
                "metadata/monsters/ghoul.ot",
                &input,
                &[Rarity::Rare],
                &MonsterIconStyle::DEFAULT,
                &plan(scripts),
            )
            .unwrap()
        };
        assert_eq!(ghoul(ICONS), input);
        for scripts in [CORPSES, BOTH] {
            assert!(
                collapsed(&text(&ghoul(scripts)))
                    .contains("on_start_Revive = { Call( tps_corpse_show ); Rise(); }")
            );
        }
    }

    /// A mixin's own corpse handler may run in place of the one in `monster.ot`.
    #[test]
    fn revive_mixins_get_the_corpse_calls_in_the_handlers_they_write() {
        let mixin = |path: &str, text: &str, scripts| {
            let input = encode_utf16_bom(text);
            let out = run(
                path,
                &input,
                &[Rarity::Rare],
                &MonsterIconStyle::DEFAULT,
                &plan(scripts),
            )
            .unwrap();
            (input, out)
        };
        for scripts in [CORPSES, BOTH] {
            let (_, abyss) = mixin(REVIVE_MIXINS[1], ABYSS, scripts);
            let abyss = text(&abyss);
            assert!(
                collapsed(&abyss).contains("on_death = { Call( tps_corpse_hide ); Fade(); }"),
                "{abyss}"
            );
            assert!(
                abyss.contains(
                    "\t\ton_revive =\r\n\t\t{\r\n\t\t\tCall( tps_corpse_show );\r\n\t\t\tUnfade();"
                ),
                "{abyss}"
            );

            let (_, expedition) = mixin(REVIVE_MIXINS[3], EXPEDITION, scripts);
            let expedition = collapsed(&text(&expedition));
            for expected in [
                "on_death = { Call( tps_corpse_hide ); Fade(); }",
                "on_spawned_dead = { Call( tps_corpse_hide ); Off(); }",
                "on_revive = { Call( tps_corpse_show ); Unfade(); }",
                "on_start_Revive = { Call( tps_corpse_show ); Rise(); }",
                "on_end_or_destroy_Revive = { Stop(); }",
            ] {
                assert!(expedition.contains(expected), "{expected}: {expedition}");
            }
            for out in [&abyss, &expedition] {
                assert!(!out.contains("tps_icon"), "{out}");
            }
            assert_eq!(abyss.matches("tps_corpse").count(), 2);
            assert_eq!(expedition.matches("tps_corpse").count(), 4);
        }
        for (path, text) in [(REVIVE_MIXINS[1], ABYSS), (REVIVE_MIXINS[3], EXPEDITION)] {
            let (input, out) = mixin(path, text, ICONS);
            assert_eq!(out, input, "{path}");
        }
    }

    #[test]
    fn every_copy_of_a_handler_gets_the_call() {
        let split = "version 3\r\nextends \"Metadata/Monsters/Monster\"\r\n\r\nclient\r\n{\r\n\tBaseEvents\r\n\t{\r\n\t\ton_construction_complete = { A(); }\r\n\t\ton_construction_complete = \"B();\"\r\n\t}\r\n\tLife\r\n\t{\r\n\t\ton_death = { Foo(); }\r\n\t}\r\n}\r\n\r\nclient\r\n{\r\n\tLife\r\n\t{\r\n\t\ton_death = { Bar(); }\r\n\t}\r\n}\r\n";
        let mut texts = files();
        texts.push(("metadata/monsters/split.ot", split));
        let plan = plan_monster_scripts(&Templates::from_texts(&texts), BOTH).unwrap();
        assert!(plan.targets("metadata/monsters/split.ot"));
        let out = run(
            "metadata/monsters/split.ot",
            &encode_utf16_bom(split),
            &[Rarity::Rare],
            &MonsterIconStyle::DEFAULT,
            &plan,
        )
        .unwrap();
        let text = collapsed(&text(&out));
        assert!(
            text.contains("BaseEvents { on_construction_complete = { Call( tps_icon_start ); A(); } on_construction_complete = { Call( tps_icon_start ); B(); } }"),
            "{text}"
        );
        assert!(
            text.contains("on_death = { Call( tps_icon_clear ); Call( tps_corpse_hide ); Foo(); }"),
            "{text}"
        );
        assert!(
            text.contains("client { Life { on_death = { Call( tps_icon_clear ); Call( tps_corpse_hide ); Bar(); } } }"),
            "{text}"
        );
        assert_eq!(text.matches("tps_icon").count(), 4);
        assert_eq!(text.matches("tps_corpse").count(), 2);
    }

    /// Another patch may drop a handler after planning. The call goes only where the
    /// handler still is, so no new handler hides an inherited one. Without the corpse
    /// script in every planned handler a body could stay hidden, so that fails instead.
    #[test]
    fn a_handler_gone_by_patch_time_is_not_created() {
        let without_death = encode_utf16_bom(&CHILD.replace("\t\ton_death = \"Bar();\"\r\n", ""));
        let child = |scripts| {
            run(
                "metadata/monsters/child.ot",
                &without_death,
                &[Rarity::Rare],
                &MonsterIconStyle::DEFAULT,
                &plan(scripts),
            )
        };
        let text = collapsed(&text(&child(ICONS).unwrap()));
        assert!(!text.contains("tps_icon_clear"), "{text}");
        assert!(text.contains("Call( tps_icon_start ); Foo();"));
        for scripts in [CORPSES, BOTH] {
            let err = child(scripts).unwrap_err().to_string();
            assert!(
                err.contains("could not add the monster scripts to metadata/monsters/child.ot"),
                "{err}"
            );
        }
    }

    #[test]
    fn nothing_chosen_leaves_the_file_alone_and_patched_input_fails() {
        let input = encode_utf16_bom(MONSTER);
        let none = plan_monster_scripts(&Templates::default(), MonsterScripts::default()).unwrap();
        assert_eq!(
            run(
                MONSTER_PATH,
                &input,
                &Rarity::ALL,
                &MonsterIconStyle::DEFAULT,
                &none
            )
            .unwrap(),
            input
        );
        for scripts in [ICONS, CORPSES, BOTH] {
            let plan = plan(scripts);
            let once = run(
                MONSTER_PATH,
                &input,
                &Rarity::ALL,
                &MonsterIconStyle::DEFAULT,
                &plan,
            )
            .unwrap();
            let err = run(
                MONSTER_PATH,
                &once,
                &Rarity::ALL,
                &MonsterIconStyle::DEFAULT,
                &plan,
            )
            .unwrap_err()
            .to_string();
            assert!(
                err.contains("metadata/monsters/monster.ot already has tps_"),
                "{err}"
            );
            assert!(err.contains("not supported yet"), "{err}");
        }
        let corpse_child = encode_utf16_bom(&CHILD.replace("Baz();", "Call( tps_corpse_show );"));
        let err = run(
            "metadata/monsters/child.ot",
            &corpse_child,
            &[Rarity::Rare],
            &MonsterIconStyle::DEFAULT,
            &plan(ICONS),
        )
        .unwrap_err();
        assert!(err.to_string().contains("already has tps_corpse"), "{err}");
    }

    #[test]
    fn a_missing_or_unreadable_root_fails_planning() {
        let broken = MONSTER.replace("Functions {}", "Functions {");
        let mut texts: Vec<(&str, &str)> = files();
        texts.retain(|(path, _)| *path != MONSTER_PATH);
        let missing = Templates::from_texts(&texts);
        texts.push((MONSTER_PATH, &broken));
        let unreadable = Templates::from_texts(&texts);
        for templates in [&missing, &unreadable] {
            for (scripts, title) in [
                (ICONS, "\"Mark monsters on the minimap\""),
                (CORPSES, "\"Remove corpses\""),
                (
                    BOTH,
                    "\"Mark monsters on the minimap\" and \"Remove corpses\"",
                ),
            ] {
                let err = plan_monster_scripts(templates, scripts)
                    .unwrap_err()
                    .to_string();
                assert!(
                    err.starts_with(
                        "metadata/monsters/monster.ot is missing or could not be read."
                    ),
                    "{err}"
                );
                assert!(
                    err.ends_with(&format!(
                        "Turn off {title} or wait for a tiny-poe2smoother update"
                    )),
                    "{err}"
                );
                assert!(!err.contains("Verify"), "{err}");
            }
        }
    }

    #[test]
    fn a_root_without_the_shared_components_fails_planning() {
        let without_actor = MONSTER.replace("Actor\r\n{\r\n\tbasic_action = \"Move\"\r\n}", "");
        let mut texts: Vec<(&str, &str)> = files();
        texts[0] = (MONSTER_PATH, &without_actor);
        let templates = Templates::from_texts(&texts);
        assert!(plan_monster_scripts(&templates, ICONS).is_ok());
        for scripts in [CORPSES, BOTH] {
            let err = plan_monster_scripts(&templates, scripts)
                .unwrap_err()
                .to_string();
            assert_eq!(
                err,
                "metadata/monsters/monster.ot no longer declares Actor.\nThis game version is not supported yet. Turn off \"Remove corpses\" or wait for a tiny-poe2smoother update"
            );
        }
    }

    /// A second definition of a handler `monster.ot` already writes could hide either copy.
    #[test]
    fn a_root_that_writes_a_script_handler_itself_fails_planning() {
        let unsupported = |titles: &str| {
            format!(
                "This game version is not supported yet. Turn off {titles} or wait for a tiny-poe2smoother update"
            )
        };
        let icons = unsupported("\"Mark monsters on the minimap\"");
        let corpses = unsupported("\"Remove corpses\"");
        let both = unsupported("\"Mark monsters on the minimap\" and \"Remove corpses\"");
        let render = "\tRender\r\n\t{\r\n\t}\r\n";
        for (component, handler, results) in [
            (
                "Actor",
                "on_start_Revive",
                [None, Some(&corpses), Some(&corpses)],
            ),
            (
                "Life",
                "on_revive",
                [Some(&icons), Some(&corpses), Some(&both)],
            ),
            (
                "BaseEvents",
                "on_delete",
                [Some(&icons), None, Some(&icons)],
            ),
            ("Life", "on_low_life", [None, None, None]),
        ] {
            let root = MONSTER.replace(
                render,
                &format!(
                    "{render}\t{component}\r\n\t{{\r\n\t\t{handler} = {{ Own(); }}\r\n\t}}\r\n"
                ),
            );
            let mut texts: Vec<(&str, &str)> = files();
            texts[0] = (MONSTER_PATH, &root);
            let templates = Templates::from_texts(&texts);
            for (scripts, expected) in [ICONS, CORPSES, BOTH].into_iter().zip(results) {
                let result = plan_monster_scripts(&templates, scripts);
                match expected {
                    Some(unsupported) => assert_eq!(
                        result.unwrap_err().to_string(),
                        format!(
                            "metadata/monsters/monster.ot already has a client {component} {handler} handler.\n{unsupported}"
                        ),
                        "{scripts:?}"
                    ),
                    None => assert!(result.is_ok(), "{component} {handler} {scripts:?}"),
                }
            }
        }
    }

    #[test]
    fn a_missing_broken_or_changed_revive_mixin_fails_planning() {
        let unbalanced = MIXIN.replace("Glow(); }", "Glow();");
        let without_revive = MIXIN.replace("on_revive", "on_death");
        for mixin in REVIVE_MIXINS {
            for replacement in [None, Some(unbalanced.as_str()), Some(&without_revive)] {
                let mut texts: Vec<(&str, &str)> = files();
                texts.retain(|(path, _)| *path != mixin);
                if let Some(text) = replacement {
                    texts.push((mixin, text));
                }
                let templates = Templates::from_texts(&texts);
                assert!(plan_monster_scripts(&templates, ICONS).is_ok());
                for scripts in [CORPSES, BOTH] {
                    let err = plan_monster_scripts(&templates, scripts)
                        .unwrap_err()
                        .to_string();
                    assert!(
                        err.starts_with(&format!(
                            "{mixin} is missing, could not be read or has no client on_revive."
                        )),
                        "{err}"
                    );
                    assert!(
                        err.ends_with(
                            "Turn off \"Remove corpses\" or wait for a tiny-poe2smoother update"
                        ),
                        "{err}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_planned_type_that_no_longer_parses_fails_with_corpses() {
        let broken =
            encode_utf16_bom(&CHILD.replace("on_revive = { Baz(); }", "on_revive = { Baz();"));
        let child = |scripts| {
            run(
                "metadata/monsters/child.ot",
                &broken,
                &[Rarity::Rare],
                &MonsterIconStyle::DEFAULT,
                &plan(scripts),
            )
        };
        assert_eq!(child(ICONS).unwrap(), broken);
        for scripts in [CORPSES, BOTH] {
            assert!(child(scripts).is_err());
        }
        let mixin = run(
            REVIVE_MIXINS[0],
            &encode_utf16_bom(&MIXIN.replace("Glow(); }", "Glow();")),
            &[Rarity::Rare],
            &MonsterIconStyle::DEFAULT,
            &plan(CORPSES),
        );
        assert!(mixin.is_err());
    }
}
