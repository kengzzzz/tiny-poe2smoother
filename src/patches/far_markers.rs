use super::catalog::{PatchId, PatchOptions};
use super::monster_icons::MARKER;
use super::object_icons::{ObjectIconStyle, ObjectKind};
use super::targeting::{ends_with_path_ci, starts_with_path_ci};
use super::text::{decode_utf16, encode_utf16_bom};
use anyhow::Result;
use std::collections::HashMap;

pub(super) const GUARD: &str = "tps_far";
pub(super) const CHARACTER: &str = "metadata/characters/character.ot";
/// Invisible in the game, and already used by the game's own room markers.
pub(super) const MODEL: &str = "Metadata/Terrain/Doodads/Tools/marker1.ao";
/// Another version may order the fields of an object line differently.
const ROOM_VERSION: &str = "version 36";
const ROOM_FOLDERS: [&str; 3] = [
    "metadata/terrain/maps/",
    "metadata/terrain/gallows/",
    "metadata/terrain/leagues/",
];
/// The kinds a map's rooms place. The client lays rooms out itself while loading, but the
/// server only sends the objects in them once the player is near. So each place gets a second,
/// client-only object that carries the far icon. The game has no spare templates to add, so
/// these replace ones that only developer test rooms use.
const CARRIERS: [(ObjectKind, &str); 7] = [
    (
        ObjectKind::BossRooms,
        "Metadata/Terrain/TestAreas/DesignerTestArea/Objects/spot1",
    ),
    (
        ObjectKind::Checkpoints,
        "Metadata/Terrain/TestAreas/DesignerTestArea/Objects/spot3",
    ),
    (
        ObjectKind::Waypoints,
        "Metadata/Terrain/TestAreas/DesignerTestArea/Objects/spot4",
    ),
    (
        ObjectKind::Exits,
        "Metadata/Terrain/TestAreas/Programming/Objects/zoom_node",
    ),
    (
        ObjectKind::Landmarks,
        "Metadata/Terrain/TestAreas/DesignLite/Objects/Ruler",
    ),
    (
        ObjectKind::Breaches,
        "Metadata/Terrain/TestAreas/DesignLite/Objects/Lever2",
    ),
    (
        ObjectKind::Supplies,
        "Metadata/Terrain/TestAreas/DomesFilming/Objects/CrowdChair",
    ),
];

/// Supply rooms don't name their chest. Each holds three of these, and the server puts the
/// supply chest on the first one and small chests on the others.
const SUPPLY_SPOT: &str = "Metadata/MiscellaneousObjects/ServerDoodadNoBlocking";

/// Icons made while the area is still being built never show, so the first character that loads
/// makes them. Timers stand still until the player first moves or acts in a new area, so the
/// icons can't wait for one. The timer only makes them again, in case the first came too early.
pub(super) const START: &str = "IfExists( globals.tps_far_any, () { globals.tps_far.Call( tps_far_start ); } );
Delay( 4.0, { If( IsLocalPlayer( this ), () { IfExists( globals.tps_far_any, () { globals.tps_far.Call( tps_far_restart ); } ); } ); } );";
/// Run by a loaded object, so the far icon on the same spot follows what the object knows.
pub(super) const SHOW: &str = "IfExists( globals.tps_far_any, () { ForEachInRangeInVariableGroup( 3, globals.tps_far, ( mark ) { mark.Call( tps_far_show ); } ); } );";
pub(super) const HIDE: &str = "IfExists( globals.tps_far_any, () { ForEachInRangeInVariableGroup( 3, globals.tps_far, ( mark ) { mark.Call( tps_far_hide ); } ); } );";

pub(super) fn is_far_kind(kind: ObjectKind) -> bool {
    CARRIERS.iter().any(|&(far, _)| far == kind)
}

pub(super) fn wants_far_markers(options: &PatchOptions) -> bool {
    CARRIERS
        .iter()
        .any(|(kind, _)| options.enabled(PatchId::ObjectIcons, kind.key()))
}

/// Every template the far markers rewrite, by its path in the index.
pub(super) fn needed_templates() -> impl Iterator<Item = String> {
    CARRIERS
        .iter()
        .map(|(_, carrier)| format!("{}.ot", carrier.to_ascii_lowercase()))
        .chain(std::iter::once(CHARACTER.to_string()))
}

/// The files `FarMarkers::patch` writes.
pub(super) fn is_far_file(path: &str) -> bool {
    is_room(path) || carried_kind(path).is_some()
}

fn is_supply_room(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    path.contains("/conquerors/encounters/")
        && path
            .rsplit('/')
            .next()
            .is_some_and(|name| name.contains("supplies"))
}

pub(super) fn is_room(path: &str) -> bool {
    ends_with_path_ci(path, ".arm")
        && ROOM_FOLDERS
            .iter()
            .any(|folder| starts_with_path_ci(path, folder))
}

#[derive(Debug)]
pub(super) struct FarMarkers {
    style: ObjectIconStyle,
    /// What each template marks, by its path in lower case without the extension.
    places: HashMap<String, ObjectKind>,
    supplies: bool,
}

impl FarMarkers {
    pub(super) fn new(style: &ObjectIconStyle) -> Self {
        Self {
            style: *style,
            places: HashMap::new(),
            supplies: false,
        }
    }

    /// `path` is a template's index path in lower case.
    pub(super) fn add(&mut self, path: &str, kind: ObjectKind) {
        let name = path.strip_suffix(".ot").unwrap_or(path);
        self.places.insert(name.to_string(), kind);
        self.supplies |= kind == ObjectKind::Supplies;
    }

    /// `None` when the far markers don't own this file.
    pub(super) fn patch(&self, path: &str, bytes: &[u8]) -> Result<Option<Vec<u8>>> {
        if let Some(kind) = carried_kind(path) {
            let text = carrier_template(&self.style.get(kind).id());
            return Ok(Some(encode_utf16_bom(&text)));
        }
        if !is_room(path) {
            return Ok(None);
        }
        let text = decode_utf16(bytes)?;
        let supply_room = self.supplies && is_supply_room(path);
        Ok(Some(self.mark_room(&text, supply_room).map_or_else(
            || bytes.to_vec(),
            |out| encode_utf16_bom(&out),
        )))
    }

    /// Adds a carrier line for each place at the end of its object list, which a `-1` line
    /// closes. The other lines keep their order, since the server builds the same room from
    /// the original file.
    fn mark_room(&self, text: &str, mut supply_room: bool) -> Option<String> {
        if text.lines().next()?.trim_end() != ROOM_VERSION {
            return None;
        }
        let mut out = String::with_capacity(text.len() + 512);
        let mut added = String::new();
        let mut name = String::new();
        let mut marked = false;
        for line in text.split_inclusive('\n') {
            if let Some(object) = RoomObject::parse(line) {
                if carrier_kind(object.template).is_some() {
                    return None;
                }
                name.clear();
                name.push_str(object.template);
                name.make_ascii_lowercase();
                let kind = if supply_room && object.template == SUPPLY_SPOT {
                    supply_room = false;
                    Some(ObjectKind::Supplies)
                } else {
                    self.places.get(&name).copied()
                };
                if let Some(carrier) = kind.and_then(carrier) {
                    object.write_as(carrier, &mut added);
                }
            } else if !added.is_empty() {
                if line.trim() == "-1" {
                    out.push_str(&added);
                    marked = true;
                }
                added.clear();
            }
            out.push_str(line);
        }
        marked.then_some(out)
    }
}

/// `x y rotation ... "model" "template" count name=value ...`
struct RoomObject<'a> {
    placement: &'a str,
    template: &'a str,
    line_end: &'static str,
}

impl<'a> RoomObject<'a> {
    fn parse(line: &'a str) -> Option<Self> {
        let mut parts = line.splitn(5, '"');
        let placement = parts.next()?;
        let mut position = placement.split_ascii_whitespace();
        for _ in 0..2 {
            position.next()?.parse::<i32>().ok()?;
        }
        let _model = parts.next()?;
        if !parts.next()?.trim().is_empty() {
            return None;
        }
        let template = parts.next()?;
        let mut tail = parts.next()?.split_ascii_whitespace();
        tail.next()?.parse::<u32>().ok()?;
        Some(Self {
            placement,
            template,
            line_end: if line.ends_with("\r\n") { "\r\n" } else { "\n" },
        })
    }

    /// The named values, like an exit's `transition`, belong to the real object only, so the
    /// count must be 0. The client refuses the whole room when a counted value is missing.
    fn write_as(&self, template: &str, out: &mut String) {
        for part in [
            self.placement,
            "\"",
            MODEL,
            "\" \"",
            template,
            "\" 0",
            self.line_end,
        ] {
            out.push_str(part);
        }
    }
}

fn carrier(kind: ObjectKind) -> Option<&'static str> {
    CARRIERS
        .iter()
        .find(|(far, _)| *far == kind)
        .map(|&(_, carrier)| carrier)
}

fn carrier_kind(template: &str) -> Option<ObjectKind> {
    CARRIERS
        .iter()
        .find(|(_, carrier)| carrier.eq_ignore_ascii_case(template))
        .map(|&(kind, _)| kind)
}

fn carried_kind(path: &str) -> Option<ObjectKind> {
    path.strip_suffix(".ot").and_then(carrier_kind)
}

fn carrier_template(icon: &str) -> String {
    format!(
        "version 3
extends \"nothing\"

Positioned
{{
	object_size = 0
	blocking = false
}}

BaseEvents
{{
	client_only = true
	no_serialise = true
}}

client
{{
	BaseEvents
	{{
		post_generation =
		{{
			this.tps_far_vis = 1;
			globals.tps_far_any = this;
			globals.tps_far += this;
		}}
	}}

	Functions
	{{
		tps_far_start =
		{{
			IfExists( this.tps_far_icon, {{}}, ()
			{{
				this.tps_far_icon = SpawnObject( '{MARKER}' );
				this.tps_far_icon.SetLocation( this.GetLocation(), 1 );
				this.tps_far_icon.SetMinimapIcon( {icon} );
			}} );
			If( this.tps_far_vis == 1, () {{ this.tps_far_icon.ShowMinimapIcon(); }} );
			If( this.tps_far_vis == 0, () {{ this.tps_far_icon.HideMinimapIcon(); }} );
		}}

		tps_far_restart =
		{{
			IfExists( this.tps_far_icon, ()
			{{
				this.tps_far_icon.HideMinimapIcon();
				this.tps_far_icon.Delete();
				this.tps_far_icon = null;
			}} );
			Call( tps_far_start );
		}}

		tps_far_show =
		{{
			this.tps_far_vis = 1;
			IfExists( this.tps_far_icon, () {{ this.tps_far_icon.ShowMinimapIcon(); }} );
		}}

		tps_far_hide =
		{{
			this.tps_far_vis = 0;
			IfExists( this.tps_far_icon, () {{ this.tps_far_icon.HideMinimapIcon(); }} );
		}}
	}}
}}
"
    )
    .replace('\n', "\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOSS: &str = "Metadata/MiscellaneousObjects/Checkpoints/Checkpoint_Endgame_Boss";
    const EXIT: &str = "Metadata/MiscellaneousObjects/AreaTransition_Animate";

    fn far() -> FarMarkers {
        let mut far = FarMarkers::new(&ObjectIconStyle::DEFAULT);
        far.add(
            &format!("{}.ot", BOSS.to_ascii_lowercase()),
            ObjectKind::BossRooms,
        );
        far.add(
            &format!("{}.ot", EXIT.to_ascii_lowercase()),
            ObjectKind::Exits,
        );
        far
    }

    fn room(objects: &str) -> String {
        format!("version 36\n2 \"next\"\nk 1 1 0 0\n{objects}-1\n-1\n6 36 \"next\"\n")
    }

    #[test]
    fn each_place_gets_a_carrier_at_the_end_of_its_list() {
        let boss = format!(
            "540 230 1.5 0 0 0 1 \"a/Checkpoint.ao\" \"{BOSS}\" 2 checkpoint_number=4 b=\"c d\"\n"
        );
        let doodad =
            "-3 7 0 0 0 0 1 \"a/b.ao\" \"Metadata/MiscellaneousObjects/Doodad\" 0\n".to_string();
        let exit = format!(
            "383 283 1 0 0 0 1 \"a/c.ao\" \"{EXIT}\" 1 transition=\"teleport1disabled-Arena\"\n"
        );
        let text = room(&format!("{boss}{doodad}{exit}"));
        let added = format!(
            "540 230 1.5 0 0 0 1 \"{MODEL}\" \"{}\" 0\n383 283 1 0 0 0 1 \"{MODEL}\" \"{}\" 0\n",
            carrier(ObjectKind::BossRooms).unwrap(),
            carrier(ObjectKind::Exits).unwrap(),
        );
        let expected = room(&format!("{boss}{doodad}{exit}{added}"));
        let marked = far().mark_room(&text, false).unwrap();
        assert_eq!(marked, expected);
        assert!(far().mark_room(&marked, false).is_none(), "marked twice");

        let crlf = text.replace('\n', "\r\n");
        assert_eq!(
            far().mark_room(&crlf, false).unwrap(),
            expected.replace('\n', "\r\n")
        );
    }

    #[test]
    fn a_supply_room_gets_one_carrier_on_its_first_spot() {
        let path =
            "metadata/terrain/gallows/leagues/conquerors/encounters/act_3/act3_supplies_01.arm";
        assert!(is_supply_room(path) && is_room(path));
        assert!(!is_supply_room(
            "metadata/terrain/gallows/leagues/conquerors/encounters/camp_01.arm"
        ));
        assert!(!is_supply_room("metadata/terrain/maps/supplies_01.arm"));

        let line = |x: i32, template: &str| format!("{x} 6 0 0 \"a/b.ao\" \"{template}\" 0\n");
        let doodad = "Metadata/MiscellaneousObjects/Doodad";
        let objects = [
            line(1, doodad),
            line(2, SUPPLY_SPOT),
            line(3, SUPPLY_SPOT),
            line(4, SUPPLY_SPOT),
        ]
        .concat();
        let bytes = encode_utf16_bom(&room(&objects));
        let mut far = far();
        assert_eq!(
            far.patch(path, &bytes).unwrap().unwrap(),
            bytes,
            "chests are off"
        );
        far.add(
            "metadata/chests/conquerors/supplieschestbase.ot",
            ObjectKind::Supplies,
        );
        let out = decode_utf16(&far.patch(path, &bytes).unwrap().unwrap()).unwrap();
        let added = format!(
            "2 6 0 0 \"{MODEL}\" \"{}\" 0\n",
            carrier(ObjectKind::Supplies).unwrap()
        );
        assert_eq!(out, room(&format!("{objects}{added}")));
        let other = path.replace("supplies", "camp");
        assert_eq!(far.patch(&other, &bytes).unwrap().unwrap(), bytes);
    }

    #[test]
    fn rooms_that_do_not_fit_stay_untouched() {
        let boss = format!("540 230 1.5 0 0 0 1 \"a/Checkpoint.ao\" \"{BOSS}\" 0\n");
        let text = room(&boss);
        assert!(far().mark_room(&text, false).is_some());
        for other in [
            String::new(),
            room(""),
            text.replace("version 36", "version 37"),
            text.replace("version 36", "version 360"),
            text.replace("-1\n-1", "5\n-1"),
            text.replace(BOSS, "Metadata/MiscellaneousObjects/Doodad"),
            text.replace("540 230", "x 230"),
            text.replace("\" 0\n", "\" a=1\n"),
        ] {
            assert!(far().mark_room(&other, false).is_none(), "{other}");
            let bytes = encode_utf16_bom(&other);
            let path = "metadata/terrain/maps/ghetto/rooms/a.arm";
            assert_eq!(far().patch(path, &bytes).unwrap().unwrap(), bytes);
        }
    }

    #[test]
    fn only_rooms_and_carriers_belong_to_the_far_markers() {
        let far = far();
        for path in [
            "metadata/terrain/maps/ghetto/rooms/a.arm",
            "Metadata/Terrain/Gallows/Act1/1_1/a.arm",
            "metadata/terrain/testareas/designertestarea/objects/spot1.ot",
        ] {
            assert!(is_far_file(path), "{path}");
        }
        for path in [
            "metadata/terrain/missions/hideouts/light/rooms/hideout.arm",
            "metadata/terrain/maps/ghetto/a.ot",
            "metadata/terrain/testareas/designertestarea/objects/spot2.ot",
            CHARACTER,
        ] {
            assert!(!is_far_file(path), "{path}");
            assert!(far.patch(path, b"").unwrap().is_none(), "{path}");
        }
    }

    #[test]
    fn each_carrier_shows_the_icon_picked_for_its_kind() {
        let far = far();
        for (kind, carrier) in CARRIERS {
            let path = format!("{}.ot", carrier.to_ascii_lowercase());
            let bytes = far.patch(&path, b"").unwrap().unwrap();
            let text = decode_utf16(&bytes).unwrap();
            let icon = ObjectIconStyle::DEFAULT.get(kind).id();
            assert!(
                text.contains(&format!("this.tps_far_icon.SetMinimapIcon( {icon} );")),
                "{text}"
            );
            assert!(text.contains("client_only = true"), "{text}");
            assert_eq!(text.matches("SpawnObject").count(), 1, "{text}");
            for (open, close) in [('{', '}'), ('(', ')')] {
                assert_eq!(text.matches(open).count(), text.matches(close).count());
            }
        }
    }
}
