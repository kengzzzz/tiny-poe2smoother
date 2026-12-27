use super::catalog::{PatchId, patch_info};
use super::datc64::{DatTable, parse_table, utf16le_string_at, with_row};
use super::dds::{Picture, repaint_preview, repaint_texture};
use super::monster_icons::IconColor;
use super::targeting::{ends_with_path_ci, eq_path_ci};
use crate::bundle::{BundleIndex, BundleStore};
use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const CONTENT_PATH: &str = "data/balance/endgamemapcontent.datc64";
const CONTENT_NAME: usize = 48;
const CONTENT_ICON: usize = 76;
const CONTENT_LEN: usize = 97;
const ICONS_PATH: &str = "data/balance/endgamemapcontentvisualidentity.datc64";
const ICON_FRAME: usize = 24;
const ICON_LEN: usize = 43;
const FRAMES_PATH: &str = "data/balance/endgamemapcontentframetype.datc64";
const FRAME_LEN: usize = 16;
const FRAME_ID: &str = "TinyPoe2SmootherDisc";
/// The game ships this frame but no table, UI file or program code uses it, so repainting it
/// changes nothing else.
const DISC_IMAGE: &str =
    "Art/2DArt/UIImages/InGame/AtlasScreen/AtlasIconContent/AtlasIconFrameArchon";
pub(super) const ATLAS_NODE_TARGETS: [&str; 4] = [
    ICONS_PATH,
    FRAMES_PATH,
    "art/textures/interface/2d/2dart/uiimages/ingame/atlasscreen/atlasiconcontent/atlasiconframearchon.dds",
    "art/textures/interface/2d/2dart/uiimages/ingame/atlasscreen/atlasiconcontent/atlasiconframearchon.dds.header",
];
/// Icons the client places by itself, so no content row names them.
const CLIENT_NAMES: [(&str, &str); 5] = [
    ("DeadlyMapBoss", "Deadly Map Boss"),
    ("Sanctified", "Cleansed"),
    ("CorruptionNexus", "Corrupted Nexus"),
    ("Corrupted", "Corruption"),
    ("DeliriumGigaMirror", "Grand Mirror"),
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AtlasHighlight {
    /// Ids of the game's node icons. Ids from older game versions stay and match nothing.
    pub nodes: BTreeSet<String>,
    pub color: IconColor,
}

impl Default for AtlasHighlight {
    fn default() -> Self {
        Self {
            nodes: [
                "PlayerSubmittedHideout",
                "DeliriumGigaMirror",
                "SanctifiedBoss",
                "AbyssOverrun",
            ]
            .map(str::to_string)
            .into(),
            color: IconColor::Cyan,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtlasNode {
    pub id: String,
    pub name: String,
    /// Other contents that share the icon, so they get marked too.
    pub also: Vec<String>,
}

/// Every node icon a player can pick, sorted by name.
pub fn load_atlas_nodes(store: &BundleStore, index: &BundleIndex) -> Result<Vec<AtlasNode>> {
    list_nodes(
        &read_table(store, index, CONTENT_PATH)?,
        &read_table(store, index, ICONS_PATH)?,
    )
}

fn read_table(store: &BundleStore, index: &BundleIndex, path: &str) -> Result<Vec<u8>> {
    if index.file_by_path(path).is_none() {
        return Err(unsupported(path, "is missing"));
    }
    store.read_file(index, path)
}

fn list_nodes(content: &[u8], icons: &[u8]) -> Result<Vec<AtlasNode>> {
    let icons = table(icons, ICONS_PATH, ICON_LEN)?;
    let content = table(content, CONTENT_PATH, CONTENT_LEN)?;
    let mut names = vec![Vec::new(); icons.row_count];
    let mut fragment_names = vec![Vec::new(); icons.row_count];
    for row in content.rows() {
        let Some(icon) = reference(row, CONTENT_ICON) else {
            continue;
        };
        let (Some(id), Some(name)) = (text(&content, row, 0), text(&content, row, CONTENT_NAME))
        else {
            return Err(unsupported(CONTENT_PATH, "has a row without a name"));
        };
        // Fragments show in a tooltip only, so another name for the same icon fits better.
        let names = if id.starts_with("DisplayOnly") {
            &mut fragment_names
        } else {
            &mut names
        };
        names
            .get_mut(icon)
            .ok_or_else(|| unsupported(CONTENT_PATH, "points past the node icons"))?
            .push(name);
    }
    let mut nodes = Vec::with_capacity(icons.row_count);
    for ((row, names), fragments) in icons.rows().zip(names).zip(fragment_names) {
        let id = text(&icons, row, 0)
            .ok_or_else(|| unsupported(ICONS_PATH, "has a row without an id"))?;
        let mut names = if names.is_empty() { fragments } else { names }.into_iter();
        let client_name = || {
            CLIENT_NAMES
                .iter()
                .find(|(client, _)| *client == id)
                .map(|(_, name)| (*name).to_string())
        };
        if let Some(name) = names.next().or_else(client_name) {
            nodes.push(AtlasNode {
                id,
                name,
                also: names.collect(),
            });
        }
    }
    nodes.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(nodes)
}

#[derive(Debug)]
pub(super) struct AtlasPlan<'a> {
    highlight: &'a AtlasHighlight,
    /// The row the disc gets in the frame table.
    disc_row: usize,
}

pub(super) fn plan_atlas_nodes<'a>(
    store: &BundleStore,
    index: &BundleIndex,
    highlight: &'a AtlasHighlight,
) -> Result<AtlasPlan<'a>> {
    AtlasPlan::new(&read_table(store, index, FRAMES_PATH)?, highlight)
}

impl<'a> AtlasPlan<'a> {
    fn new(frames: &[u8], highlight: &'a AtlasHighlight) -> Result<Self> {
        let frames = table(frames, FRAMES_PATH, FRAME_LEN)?;
        Ok(Self {
            highlight,
            disc_row: disc_row(&frames).unwrap_or(frames.row_count),
        })
    }
}

fn disc_row(frames: &DatTable<'_>) -> Option<usize> {
    frames
        .rows()
        .position(|row| text(frames, row, 0).as_deref() == Some(FRAME_ID))
}

pub(super) fn atlas_nodes(path: &str, bytes: &[u8], plan: &AtlasPlan<'_>) -> Result<Vec<u8>> {
    if eq_path_ci(path, ICONS_PATH) {
        return mark_picked_icons(bytes, plan);
    }
    if eq_path_ci(path, FRAMES_PATH) {
        let frames = table(bytes, FRAMES_PATH, FRAME_LEN)?;
        if disc_row(&frames).is_some() {
            return Ok(bytes.to_vec());
        }
        return with_row(bytes, &[FRAME_ID, DISC_IMAGE])
            .ok_or_else(|| unsupported(path, "is not a readable table"));
    }
    let disc = disc_picture(plan.highlight.color);
    let repaint = if ends_with_path_ci(path, ".header") {
        repaint_preview
    } else {
        repaint_texture
    };
    repaint(bytes, &disc).map_err(|problem| unsupported(path, problem))
}

fn mark_picked_icons(bytes: &[u8], plan: &AtlasPlan<'_>) -> Result<Vec<u8>> {
    let icons = table(bytes, ICONS_PATH, ICON_LEN)?;
    let mut out = bytes.to_vec();
    let mut marked = 0;
    for (at, row) in icons.rows().enumerate() {
        if reference(row, ICON_FRAME).is_some_and(|frame| frame > plan.disc_row) {
            return Err(unsupported(ICONS_PATH, "points past the node frames"));
        }
        let picked =
            text(&icons, row, 0).is_some_and(|id| plan.highlight.nodes.contains(id.as_str()));
        if picked {
            let cell = 4 + at * icons.row_len + ICON_FRAME;
            out[cell..cell + 8].copy_from_slice(&(plan.disc_row as u64).to_le_bytes());
            marked += 1;
        }
    }
    if marked == 0 {
        bail!(
            "None of the picked Atlas nodes exist in this game version. Open Atlas nodes to pick others."
        );
    }
    Ok(out)
}

/// The size of the game's own frame textures. The frame fills the first 160 pixels of it, and
/// the icon shows through a hole 47 pixels around the center.
const FRAME_TEXTURE: u32 = 168;
const FRAME_CENTER: f32 = 80.0;

/// A thin ring was hard to spot on the zoomed out Atlas, so the whole node is filled. The game
/// draws the frame over the icon, which stays readable through the middle. The dark edge keeps
/// bright colors visible on snow and sand.
fn disc_picture(color: IconColor) -> Picture {
    const EDGE: [f32; 3] = [0.02, 0.03, 0.05];
    const TINT: f32 = 0.7;
    let color = color.rgb().map(|channel| f32::from(channel) / 255.0);
    let band = color.map(|channel| channel + (1.0 - channel) * 0.25);
    let premultiplied = |[r, g, b]: [f32; 3], alpha: f32| [r * alpha, g * alpha, b * alpha, alpha];
    Picture::paint(FRAME_TEXTURE, |x, y| {
        let radius = (x - FRAME_CENTER).hypot(y - FRAME_CENTER);
        match radius {
            ..46.0 => premultiplied(color, TINT),
            46.0..72.0 => premultiplied(band, 1.0),
            _ => premultiplied(EDGE, ((80.0 - radius) / 2.5).clamp(0.0, 1.0)),
        }
    })
}

fn table<'a>(bytes: &'a [u8], path: &str, row_len: usize) -> Result<DatTable<'a>> {
    parse_table(bytes)
        .filter(|table| table.row_len == row_len)
        .ok_or_else(|| unsupported(path, "changed layout"))
}

/// A row number in another table, or `None` for the game's null.
fn reference(row: &[u8], at: usize) -> Option<usize> {
    const NULL: u64 = 0xfefe_fefe_fefe_fefe;
    let value = cell(row, at)?;
    (value != NULL).then(|| usize::try_from(value).unwrap_or(usize::MAX))
}

fn text(table: &DatTable<'_>, row: &[u8], at: usize) -> Option<String> {
    utf16le_string_at(table.heap(), usize::try_from(cell(row, at)?).ok()?)
}

fn cell(row: &[u8], at: usize) -> Option<u64> {
    let bytes = row.get(at..at + 8)?;
    Some(u64::from_le_bytes(bytes.try_into().ok()?))
}

pub(super) fn unsupported(path: &str, problem: &str) -> anyhow::Error {
    anyhow!(
        "{path} {problem}.\n\
         This game version is not supported yet. Turn off \"{}\" or wait for a tiny-poe2smoother update",
        patch_info(PatchId::AtlasNodes).title
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::patches::transform_tests::{gear_dds, gear_header};

    const NULL: u64 = 0xfefe_fefe_fefe_fefe;

    enum Cell<'a> {
        Text(&'a str),
        Number(u64),
    }
    use Cell::{Number, Text};

    fn table_of(row_len: usize, rows: &[&[(usize, Cell<'_>)]]) -> Vec<u8> {
        let mut heap = vec![0xbb; 8];
        let mut out = (rows.len() as u32).to_le_bytes().to_vec();
        for cells in rows {
            let mut row = vec![0; row_len];
            for (at, cell) in *cells {
                let value = match cell {
                    Text(text) => {
                        let offset = heap.len() as u64;
                        heap.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
                        heap.extend([0; 4]);
                        offset
                    }
                    Number(value) => *value,
                };
                row[*at..at + 8].copy_from_slice(&value.to_le_bytes());
            }
            out.extend(row);
        }
        out.extend(heap);
        out
    }

    fn frames() -> Vec<u8> {
        table_of(
            FRAME_LEN,
            &[
                &[(0, Text("Regular")), (8, Text("Art/Frame"))],
                &[(0, Text("Special")), (8, Text("Art/FrameSpecial"))],
            ],
        )
    }

    fn icons() -> Vec<u8> {
        table_of(
            ICON_LEN,
            &[
                &[(0, Text("Breach")), (ICON_FRAME, Number(0))],
                &[(0, Text("FortressTower")), (ICON_FRAME, Number(1))],
                &[(0, Text("DeliriumGigaMirror")), (ICON_FRAME, Number(0))],
                &[(0, Text("Unnamed")), (ICON_FRAME, Number(NULL))],
                &[(0, Text("Fragment")), (ICON_FRAME, Number(0))],
            ],
        )
    }

    fn content() -> Vec<u8> {
        let row = |id, name, icon| {
            [
                (0, Text(id)),
                (CONTENT_NAME, Text(name)),
                (CONTENT_ICON, Number(icon)),
            ]
        };
        table_of(
            CONTENT_LEN,
            &[
                &row("DisplayOnlyBreach", "Precursor Fragment: Breach", 0),
                &row("Breach", "Breach", 0),
                &row("BreachMore", "More Breaches", 0),
                &row("Hidden", "[DNT] Hidden", NULL),
                &row("Tower", "Precursor Tower", 1),
                &row("DisplayOnlyFragment", "Precursor Fragment: Tower", 4),
            ],
        )
    }

    fn frame_rows(bytes: &[u8]) -> Vec<u64> {
        let table = parse_table(bytes).unwrap();
        table
            .rows()
            .map(|row| cell(row, ICON_FRAME).unwrap())
            .collect()
    }

    fn picks(nodes: &[&str]) -> AtlasHighlight {
        AtlasHighlight {
            nodes: nodes.iter().map(|node| (*node).to_string()).collect(),
            ..AtlasHighlight::default()
        }
    }

    #[test]
    fn nodes_are_named_by_the_game_and_grouped_by_icon() {
        let nodes = list_nodes(&content(), &icons()).unwrap();
        let listed: Vec<_> = nodes
            .iter()
            .map(|node| (node.id.as_str(), node.name.as_str(), node.also.join(", ")))
            .collect();
        assert_eq!(
            listed,
            [
                ("Breach", "Breach", "More Breaches".to_string()),
                ("DeliriumGigaMirror", "Grand Mirror", String::new()),
                ("Fragment", "Precursor Fragment: Tower", String::new()),
                ("FortressTower", "Precursor Tower", String::new()),
            ]
        );
    }

    #[test]
    fn picked_nodes_get_the_new_frame_row_and_others_keep_theirs() {
        let highlight = picks(&["FortressTower", "DeliriumGigaMirror", "FromAnOlderGame"]);
        let plan = AtlasPlan::new(&frames(), &highlight).unwrap();
        assert_eq!(plan.disc_row, 2);

        let before = icons();
        let out = atlas_nodes(ICONS_PATH, &before, &plan).unwrap();
        assert_eq!(frame_rows(&out), [0, 2, 2, NULL, 0]);
        assert_eq!(out.len(), before.len());
        let changed = out.iter().zip(&before).filter(|(a, b)| a != b).count();
        assert_eq!(changed, 2, "only the two frame cells");

        let out = atlas_nodes(FRAMES_PATH, &frames(), &plan).unwrap();
        let table = parse_table(&out).unwrap();
        let rows: Vec<_> = table
            .rows()
            .map(|row| (text(&table, row, 0).unwrap(), text(&table, row, 8).unwrap()))
            .collect();
        let expected = [
            ("Regular", "Art/Frame"),
            ("Special", "Art/FrameSpecial"),
            (FRAME_ID, DISC_IMAGE),
        ];
        assert_eq!(
            rows,
            expected.map(|(id, image)| (id.to_string(), image.to_string()))
        );
    }

    #[test]
    fn a_patched_frame_table_keeps_one_disc_row() {
        let highlight = AtlasHighlight::default();
        let plan = AtlasPlan::new(&frames(), &highlight).unwrap();
        let once = atlas_nodes(FRAMES_PATH, &frames(), &plan).unwrap();
        let plan = AtlasPlan::new(&once, &highlight).unwrap();
        assert_eq!(plan.disc_row, 2);
        assert_eq!(atlas_nodes(FRAMES_PATH, &once, &plan).unwrap(), once);
    }

    #[test]
    fn picks_that_match_nothing_are_an_error() {
        for nodes in [&[][..], &["FromAnOlderGame"]] {
            let highlight = picks(nodes);
            let plan = AtlasPlan::new(&frames(), &highlight).unwrap();
            let err = atlas_nodes(ICONS_PATH, &icons(), &plan).unwrap_err();
            assert!(
                err.to_string().contains("Open Atlas nodes to pick others"),
                "{err}"
            );
        }
    }

    /// A wrong row number would make the game read past a table.
    #[test]
    fn a_changed_layout_is_refused() {
        let highlight = AtlasHighlight::default();
        let wide = table_of(24, &[&[(0, Text("Regular"))]]);
        let err = AtlasPlan::new(&wide, &highlight).unwrap_err().to_string();
        assert!(err.starts_with(FRAMES_PATH) && err.contains("\"Highlight Atlas nodes\""));

        let plan = AtlasPlan::new(&frames(), &highlight).unwrap();
        let past = table_of(
            ICON_LEN,
            &[&[(0, Text("FortressTower")), (ICON_FRAME, Number(9))]],
        );
        for icons in [past, wide.clone(), Vec::new()] {
            assert!(atlas_nodes(ICONS_PATH, &icons, &plan).is_err());
        }
        let stray = table_of(
            CONTENT_LEN,
            &[&[
                (0, Text("Tower")),
                (CONTENT_NAME, Text("Precursor Tower")),
                (CONTENT_ICON, Number(5)),
            ]],
        );
        for content in [stray, wide] {
            assert!(list_nodes(&content, &icons()).is_err());
        }
        assert!(atlas_nodes(ATLAS_NODE_TARGETS[2], b"DDS ", &plan).is_err());
        assert!(atlas_nodes(ATLAS_NODE_TARGETS[3], b"DDS ", &plan).is_err());
    }

    #[test]
    fn the_disc_is_painted_in_both_files_and_keeps_their_headers() {
        let highlight = AtlasHighlight::default();
        let plan = AtlasPlan::new(&frames(), &highlight).unwrap();
        for (path, before, header) in [
            (ATLAS_NODE_TARGETS[2], gear_dds(), 148),
            (ATLAS_NODE_TARGETS[3], gear_header(), 156),
        ] {
            let out = atlas_nodes(path, &before, &plan).unwrap();
            assert_eq!(out.len(), before.len());
            assert_eq!(out[..header], before[..header]);
            assert_ne!(out[header..], before[header..]);
            assert_eq!(atlas_nodes(path, &out, &plan).unwrap(), out);
        }
    }

    #[test]
    fn the_disc_fills_the_node_and_lets_the_icon_show_through() {
        for color in IconColor::ALL {
            let disc = disc_picture(color);
            let alpha = |x: u32, y: u32| disc.pixel(x, y)[3];
            for (x, y) in [(80, 80), (80, 38), (110, 80)] {
                let over_icon = alpha(x, y);
                assert!(
                    (170..190).contains(&over_icon),
                    "{color:?} is {over_icon} over the icon at {x}, {y}"
                );
            }
            for (x, y) in [(80, 20), (20, 80), (125, 125)] {
                assert_eq!(alpha(x, y), 255, "{color:?} around the icon at {x}, {y}");
            }
            for at in 0..FRAME_TEXTURE {
                assert_eq!(alpha(at, 160), 0, "{color:?} is cut off below at {at}");
                assert_eq!(
                    alpha(160, at),
                    0,
                    "{color:?} is cut off at the right at {at}"
                );
            }
            let [r, g, b, a] = disc.pixel(80, 80);
            assert!(r.max(g).max(b) <= a, "{color:?} is not premultiplied");
        }
    }
}
