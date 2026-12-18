use super::catalog::{PatchId, PatchOptions, patch_info};
use super::client_strings::compact_mod_lines;
use super::color_mods::ColorMatcher;
use super::effect_skills::{EffectLevel, EffectsFilter};
use super::minimap::{MinimapStyle, recolor, reveal_floor};
use super::monster_icons::{MonsterIconStyle, MonsterPlan, monster_scripts};
use super::object_icons::{ObjectPlan, object_icons, without_comments};
use super::targeting::{
    EFFECT_PROTECTED_PREFIXES, PARTICLE_PROTECTED_PREFIXES, ends_with_path_ci,
    is_startup_scene_protected, normalize_path, patch_applies_path, patch_targets_path,
};
use super::text::{
    decode_utf16, decode_utf16_lossless, empty_named_blocks, encode_utf16_bom, find_matching_brace,
    remove_function_calls, replace_array_property, replace_utf16, strip_client_blocks,
};
use anyhow::{Result, anyhow, bail};
use regex::Regex;
use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::LazyLock;

static RAIN_INTENSITY_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"("rain_intensity":\s*)([^,\r\n}]+)(,?)"#).unwrap());
static CLOUDS_INTENSITY_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"("clouds_intensity":\s*)([^,\r\n}]+)(,?)"#).unwrap());
static BLOOM_SAMPLE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"float3\s+bloom\s*=\s*SAMPLE_TEX2DLOD\s*\(\s*bloom_sampler\b[^;]*;").unwrap()
});
static BLOOM_DECLARATION_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"TEXTURE2D_DECL\s*\(\s*bloom_sampler\s*\)").unwrap());
// Longest types first so float4x4 never half-matches float. Parameters allow
// one nested paren level for macro params.
static HLSL_FUNCTION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\b(float4x4|float3x3|float2x2|float4|float3|float2|float|void|OutPixel)\s+\w+\s*\((?:[^()]|\([^()]*\))*\)",
    )
    .unwrap()
});
static EFFECT_KEEP_BLOCKS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    [
        "ClientAnimationController",
        "SoundEvents",
        "BoneGroups",
        "AnimatedRender",
        "SkinMesh",
    ]
    .into_iter()
    .collect()
});
// Only these block bodies are emptied. This reproduces the captured output byte for byte.
static SOUND_EMPTY_BLOCKS: LazyLock<HashSet<&'static str>> =
    LazyLock::new(|| ["SoundEvents", "SoundParams"].into_iter().collect());

/// The client ignores a misspelled layer name and falls back to its default values.
const ATMOSPHERE_LAYERS: &[(&str, &str)] = &[
    ("area", "area"),
    ("fog", "fog"),
    ("screenspace_fog", "screenspace_fog"),
    ("effect_spawner", "effect_spawner"),
];
const LIGHT_LAYERS: &[&str] = &[
    "directional_light",
    "player_light",
    "environment_mapping",
    "global_illumination",
];
const POST_PROCESS_SWITCHES: &[(&str, &str)] = &[
    ("vignette", "vignette_enable"),
    ("depth_of_field", "dof_enable"),
    ("desaturation", "desaturation_enable"),
];
/// The switch that hides each loading screen element, its id and its block type.
const LOADING_SCREEN_ELEMENTS: &[(Option<&str>, &str, &str)] = &[
    (None, "loading_screen_area_image", "Picture"),
    (Some("tip"), "loading_screen_tip_label", "Label"),
    (Some("area_name"), "loading_screen_area_name", "Label"),
];
const DDS_HEADER_LEN: usize = 128;
const PREVIEW_AT: usize = 28;
const DX10_DDS_HEADER_LEN: usize = 148;
const DXGI_BC7: [u32; 2] = [98, 99];
// BC7 mode 6 with every endpoint, p-bit and index at zero decodes to transparent black.
const TRANSPARENT_BC7_BLOCK: [u8; 16] = [0x40, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
const RGBA_MASKS: [u32; 4] = [0xff, 0xff00, 0xff_0000, 0xff00_0000];
const TOWN_PORTALS_PREFIX: &str = "metadata/effects/microtransactions/town_portals/";
static DEFAULT_OPTIONS: PatchOptions = PatchOptions::new();

#[derive(Clone, Copy)]
pub(super) struct TransformCtx<'a> {
    pub zoom: f64,
    pub minimap: &'a MinimapStyle,
    pub monster_icons: &'a MonsterIconStyle,
    /// `None` when neither monster script patch is selected.
    pub monsters: Option<&'a MonsterPlan>,
    /// `None` when object icons aren't selected.
    pub objects: Option<&'a ObjectPlan>,
    pub options: &'a PatchOptions,
    pub color: Option<&'a ColorMatcher>,
    /// `None` means every folder is Reduced.
    pub effects: Option<&'a EffectsFilter>,
}

impl Default for TransformCtx<'_> {
    fn default() -> Self {
        Self {
            zoom: 2.4,
            minimap: &MinimapStyle::DEFAULT,
            monster_icons: &MonsterIconStyle::DEFAULT,
            monsters: None,
            objects: None,
            options: &DEFAULT_OPTIONS,
            color: None,
            effects: None,
        }
    }
}

/// Transformed bytes for one target, or `None` when `patch` doesn't target `path`.
#[doc(hidden)]
pub fn audit_transform(patch: PatchId, path: &str, bytes: &[u8]) -> Option<Result<Vec<u8>>> {
    if !patch_targets_path(patch, path) || !patch_applies_path(patch, path) {
        return None;
    }
    Some(transform(patch, path, bytes, TransformCtx::default()))
}

pub(super) fn transform(
    patch: PatchId,
    path: &str,
    bytes: &[u8],
    ctx: TransformCtx<'_>,
) -> Result<Vec<u8>> {
    match patch {
        PatchId::Camera => camera(path, bytes, ctx.zoom),
        PatchId::Minimap => minimap(path, bytes, ctx.minimap),
        PatchId::AtlasFog => atlas_fog(bytes),
        PatchId::ColorMods => match ctx.color {
            Some(matcher) => matcher.colorize(bytes),
            None => Ok(bytes.to_vec()),
        },
        PatchId::Atmosphere => atmosphere(bytes, ctx.options),
        PatchId::Shadow => replace_utf16(
            bytes,
            &[("\"shadows_enabled\": true", "\"shadows_enabled\": false")],
        ),
        PatchId::Light => light(bytes, ctx.options),
        PatchId::PostProcess => post_process(bytes, ctx.options),
        PatchId::Delirium => delirium(bytes),
        PatchId::Particles => {
            if keeps_original(path, ctx) {
                Ok(bytes.to_vec())
            } else {
                particles(path, bytes)
            }
        }
        PatchId::Effects => effects(path, bytes, ctx.effects),
        PatchId::DisableSounds => strip_sounds(path, bytes),
        PatchId::SkillSounds => strip_sounds(path, bytes),
        PatchId::MonsterSounds => strip_sounds(path, bytes),
        PatchId::MtxSoft => {
            if keeps_original(path, ctx) {
                Ok(bytes.to_vec())
            } else {
                mtx_soft(path, bytes, ctx.options)
            }
        }
        PatchId::CompactModLines => compact_mod_lines(bytes, ctx.options),
        PatchId::MonsterHpBar => monster_hp_bar(bytes),
        PatchId::MonsterIcons | PatchId::Corpses => ctx.monsters.map_or_else(
            || Ok(bytes.to_vec()),
            |plan| monster_scripts(path, bytes, ctx.options, ctx.monster_icons, plan),
        ),
        PatchId::ObjectIcons => object_icons(path, bytes, ctx.objects),
        PatchId::BlackScreen => black_screen(bytes),
        PatchId::LoadingScreen => loading_screen(path, bytes, ctx.options),
    }
}

fn keeps_original(path: &str, ctx: TransformCtx<'_>) -> bool {
    ctx.effects
        .is_some_and(|filter| filter.level_for(path) == EffectLevel::Full)
}

fn camera(path: &str, bytes: &[u8], zoom: f64) -> Result<Vec<u8>> {
    let mut text = decode_utf16(bytes)?;
    if path.eq_ignore_ascii_case("metadata/characters/character.ot") {
        let zoom = format!("{zoom:.1}");
        let mut lines: Vec<String> = text.split("\r\n").map(str::to_string).collect();
        if let Some(index) = lines
            .iter()
            .position(|line| line.contains("CreateCameraZoomNode"))
        {
            lines[index] = format!(
                "\ton_initial_position_set = {{CreateCameraZoomNode(5000.0, 5000.0, {zoom});}} "
            );
        } else if let Some(index) = lines.iter().position(|line| line.contains("team = 1")) {
            lines.insert(
                index + 1,
                format!(
                    "\ton_initial_position_set = {{CreateCameraZoomNode(5000.0, 5000.0, {zoom});}} "
                ),
            );
        }
        text = lines.join("\r\n");
        return Ok(encode_utf16_bom(&text));
    }

    let functions = [
        "CreateCameraZoomNode",
        "ClearCameraZoomNodes",
        "CreateCameraLookAtNode",
        "CreateCameraPanNode",
        "ClearCameraPanNode",
        "ClearCameraPanNodes",
        "SetCustomCameraSpeed",
        "RemoveCustomCameraSpeed",
        "FaceCamera",
    ];
    if !functions.iter().any(|func| text.contains(func)) {
        return Ok(bytes.to_vec());
    }
    for func in functions {
        text = remove_function_calls(&text, func);
    }
    Ok(encode_utf16_bom(&text))
}

fn minimap(path: &str, bytes: &[u8], style: &MinimapStyle) -> Result<Vec<u8>> {
    let text = String::from_utf8_lossy(bytes);
    let style = style.clamped();
    let patched = if ends_with_path_ci(path, "minimap_visibility_pixel.hlsl") {
        reveal_floor(&text, &style)
    } else if ends_with_path_ci(path, "minimap_blending_pixel.hlsl") {
        recolor(&text, &style)
    } else {
        text.into_owned()
    };
    Ok(patched.into_bytes())
}

fn atlas_fog(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut text = decode_utf16(bytes)?;
    text = replace_array_property(text, "nodes");
    text = replace_array_property(text, "links");
    Ok(encode_utf16_bom(&text))
}

fn atmosphere(bytes: &[u8], options: &PatchOptions) -> Result<Vec<u8>> {
    let mut text = decode_utf16(bytes)?;
    for (key, layer) in ATMOSPHERE_LAYERS {
        if options.enabled(PatchId::Atmosphere, key) {
            text = disable_layer(&text, layer);
        }
    }
    for (key, regex) in [
        ("rain", &RAIN_INTENSITY_RE),
        ("clouds", &CLOUDS_INTENSITY_RE),
    ] {
        if options.enabled(PatchId::Atmosphere, key) {
            text = regex.replace_all(&text, "${1}0.0${3}").into_owned();
        }
    }
    Ok(encode_utf16_bom(&text))
}

fn light(bytes: &[u8], options: &PatchOptions) -> Result<Vec<u8>> {
    let mut text = decode_utf16(bytes)?;
    for layer in LIGHT_LAYERS {
        if options.enabled(PatchId::Light, layer) {
            text = disable_layer(&text, layer);
        }
    }
    Ok(encode_utf16_bom(&text))
}

fn disable_layer(text: &str, layer: &str) -> String {
    text.replace(&format!("\"{layer}\""), &format!("\"x{}\"", &layer[1..]))
}

fn post_process(bytes: &[u8], options: &PatchOptions) -> Result<Vec<u8>> {
    let mut text = String::from_utf8_lossy(bytes).into_owned();
    for (key, flag) in POST_PROCESS_SWITCHES {
        if !options.enabled(PatchId::PostProcess, key) {
            continue;
        }
        let check = Regex::new(&format!(r"if\s*\(\s*{flag}\s*\)")).expect("valid regex");
        if let Cow::Owned(replaced) = check.replace_all(&text, "if( 0 )") {
            text = replaced;
            continue;
        }
        // BlackScreen stubs leave the flag only in its declaration. Anything else means
        // the shader changed.
        let declaration =
            Regex::new(&format!(r"\b(?:uint|bool)\s+{flag}\s*;")).expect("valid regex");
        if !(declaration.is_match(&text) && text.matches(flag).count() == 1) {
            bail!(
                "postprocessuber.hlsl no longer has the expected {flag} switch.\n\
                 Verify game files or wait for a tiny-poe2smoother update"
            );
        }
    }
    if options.enabled(PatchId::PostProcess, "bloom") {
        text = remove_bloom(text)?;
    }
    Ok(text.into_bytes())
}

fn remove_bloom(text: String) -> Result<String> {
    if let Cow::Owned(replaced) = BLOOM_SAMPLE_RE.replace_all(&text, "float3 bloom = (float3)0;") {
        return Ok(replaced);
    }
    // BlackScreen stubs and an earlier pass leave the sampler only in its declaration.
    if !(BLOOM_DECLARATION_RE.is_match(&text) && text.matches("bloom_sampler").count() == 1) {
        bail!(
            "postprocessuber.hlsl no longer has the expected bloom sample.\n\
             Verify game files or wait for a tiny-poe2smoother update"
        );
    }
    Ok(text)
}

fn delirium(bytes: &[u8]) -> Result<Vec<u8>> {
    let text = decode_utf16(bytes)?;
    let out = if text.contains("Metadata/FmtParent") && !text.contains("AnimatedRender") {
        "version 3\nextends \"Metadata/FmtParent\"".to_string()
    } else if text.contains("Metadata/FmtParent") && text.contains("AnimatedRender") {
        "version 3\nextends \"Metadata/FmtParent\"\n\nclient\n{\n\tAnimatedRender\n\t{\n\t\tcannot_be_disabled = true\n\t}\n}".to_string()
    } else if text.contains("Metadata/Parent") {
        "version 3\nextends \"Metadata/Parent\"\n\nBaseAnimationEvents\n{\n}\n\nAnimationController\n{\n\tmetadata = \"Art/Models/Effects/enviro_effects/weather_attachments/generic_rig/weather_rig.amd\"\n}\n\nclient\n{\n    ClientAnimationController\n    {\n        skeleton = \"Art/Models/Effects/enviro_effects/weather_attachments/generic_rig/weather_rig.ast\"\n    }\n\n    BoneGroups\n    {\n        bone_group = \"box false aux_box1 aux_box2 aux_box3 \"\n    }\n}".to_string()
    } else {
        text
    };
    Ok(encode_utf16_bom(&out))
}

/// `.epk` must be empty because a bare "0" fails with "Unexpected token 0".
/// `.pet` and `.trl` take BOM + "0".
fn blank_effect_data(path: &str) -> Option<Vec<u8>> {
    if ends_with_path_ci(path, ".epk") {
        return Some(encode_utf16_bom(""));
    }
    if ends_with_path_ci(path, ".pet") || ends_with_path_ci(path, ".trl") {
        return Some(encode_utf16_bom("0"));
    }
    None
}

fn particles(path: &str, bytes: &[u8]) -> Result<Vec<u8>> {
    let normalized = normalize_path(path);
    if PARTICLE_PROTECTED_PREFIXES
        .iter()
        .any(|prefix| normalized.starts_with(prefix))
    {
        return Ok(bytes.to_vec());
    }
    Ok(encode_utf16_bom("0"))
}

fn effects(path: &str, bytes: &[u8], filter: Option<&EffectsFilter>) -> Result<Vec<u8>> {
    // Full wins even for candidates collected by other patches, like SkillSounds.
    let level = filter.map_or(EffectLevel::Reduced, |filter| filter.level_for(path));
    if level == EffectLevel::Full {
        return Ok(bytes.to_vec());
    }
    let normalized = normalize_path(path);
    if is_startup_scene_protected(path) {
        return Ok(bytes.to_vec());
    }
    if EFFECT_PROTECTED_PREFIXES
        .iter()
        .any(|prefix| normalized.starts_with(prefix))
    {
        return Ok(bytes.to_vec());
    }
    if !(ends_with_path_ci(path, ".ao") || ends_with_path_ci(path, ".aoc")) {
        return Ok(bytes.to_vec());
    }
    let text = decode_utf16(bytes)?;
    Ok(encode_utf16_bom(&strip_client_blocks(
        &text,
        &EFFECT_KEEP_BLOCKS,
    )))
}

fn strip_sounds(path: &str, bytes: &[u8]) -> Result<Vec<u8>> {
    let normalized = normalize_path(path);
    if is_startup_scene_protected(path) {
        return Ok(bytes.to_vec());
    }
    if EFFECT_PROTECTED_PREFIXES
        .iter()
        .any(|prefix| normalized.starts_with(prefix))
    {
        return Ok(bytes.to_vec());
    }
    let Some(text) = decode_utf16_lossless(bytes)? else {
        return Ok(bytes.to_vec());
    };
    Ok(encode_utf16_bom(&empty_named_blocks(
        &text,
        &SOUND_EMPTY_BLOCKS,
    )))
}

fn mtx_soft(path: &str, bytes: &[u8], options: &PatchOptions) -> Result<Vec<u8>> {
    if is_startup_scene_protected(path) {
        return Ok(bytes.to_vec());
    }
    if !options.enabled(PatchId::MtxSoft, "town_portals")
        && normalize_path(path).starts_with(TOWN_PORTALS_PREFIX)
    {
        return Ok(bytes.to_vec());
    }
    // The captured soft-mtx output never edits .ao or .aoc files.
    if let Some(blanked) = blank_effect_data(path) {
        return Ok(blanked);
    }
    Ok(bytes.to_vec())
}

/// One base life and ES on the shared monster template keeps HP bars always visible.
fn monster_hp_bar(bytes: &[u8]) -> Result<Vec<u8>> {
    let text = decode_utf16(bytes)?;
    if text.contains("base_maximum_energy_shield = 1") || text.contains("base_maximum_life = 1") {
        return Ok(bytes.to_vec());
    }
    let mut lines: Vec<String> = text.split("\r\n").map(str::to_string).collect();
    let insert_at = lines
        .iter()
        .position(|line| line.contains("item_drop_slots = 1"))
        .map(|index| index + 1)
        .or_else(|| stats_block_body_start(&lines));
    let Some(index) = insert_at else {
        return Ok(bytes.to_vec());
    };
    lines.insert(index, "\tbase_maximum_life = 1".to_string());
    lines.insert(index, "\tbase_maximum_energy_shield = 1".to_string());
    Ok(encode_utf16_bom(&lines.join("\r\n")))
}

fn loading_screen(path: &str, bytes: &[u8], options: &PatchOptions) -> Result<Vec<u8>> {
    if ends_with_path_ci(path, ".dds") {
        return blank_bc7_texture(path, bytes);
    }
    if ends_with_path_ci(path, ".dds.header") {
        return blank_texture_preview(path, bytes);
    }
    let mut text = decode_utf16(bytes)?;
    for &(option, id, kind) in LOADING_SCREEN_ELEMENTS {
        if option.is_none_or(|key| options.enabled(PatchId::LoadingScreen, key)) {
            text = hide_ui_element(&text, id, kind)?;
        }
    }
    Ok(encode_utf16_bom(&text))
}

fn hide_ui_element(text: &str, id: &str, kind: &str) -> Result<String> {
    // Read from a copy with comments blanked, so commented-out ids and blocks don't count.
    let code = without_comments(text);
    let code: Vec<&str> = code.split("\r\n").collect();
    let mut lines: Vec<Cow<'_, str>> = text.split("\r\n").map(Cow::Borrowed).collect();
    let mut found = (0..code.len()).filter(|&at| ui_property(code[at]) == Some(("id", id)));
    let block = match (found.next(), found.next()) {
        (Some(at), None) => ui_block(&code, at)
            .filter(|&(start, _)| code[start].split_whitespace().nth(1) == Some(kind))
            .map(|block| (at, block)),
        _ => None,
    };
    let Some((at, (start, end))) = block else {
        bail!(
            "arealoadingscreen.ui no longer has exactly one {kind} with the id {id}.\n\
             This game version is not supported yet. Turn off \"{}\" or wait for a tiny-poe2smoother update",
            patch_info(PatchId::LoadingScreen).title
        );
    };
    let mut depth = 0usize;
    let mut rewritten = false;
    for (line, code) in lines[start + 1..end].iter_mut().zip(&code[start + 1..end]) {
        match ui_keyword(code) {
            Some("begin" | "template") => depth += 1,
            Some("end") => depth = depth.saturating_sub(1),
            _ if depth == 0 && ui_property(code).is_some_and(|(key, _)| key == "visible") => {
                *line = Cow::Owned(format!("{}visible = false;", indent(line)));
                rewritten = true;
            }
            _ => {}
        }
    }
    if !rewritten {
        let hidden = format!("{}visible = false;", indent(&lines[at]));
        lines.insert(at + 1, Cow::Owned(hidden));
    }
    Ok(lines.join("\r\n"))
}

pub(super) fn gears_unsupported(path: &str, problem: &str) -> anyhow::Error {
    anyhow!(
        "{path} {problem}.\n\
         This game version is not supported yet. Turn off Gears in \"{}\" or wait for a tiny-poe2smoother update",
        patch_info(PatchId::LoadingScreen).title
    )
}

fn blank_bc7_texture(path: &str, bytes: &[u8]) -> Result<Vec<u8>> {
    let Some((header, blocks)) = bytes.split_at_checked(DX10_DDS_HEADER_LEN) else {
        return Err(gears_unsupported(path, "is not a DDS texture"));
    };
    let field = |at| le_u32(header, at);
    if &header[..4] != b"DDS " || field(4) != 124 {
        return Err(gears_unsupported(path, "is not a DDS texture"));
    }
    if &header[84..88] != b"DX10"
        || !DXGI_BC7.contains(&field(128))
        || field(132) != 3
        || field(140) != 1
    {
        return Err(gears_unsupported(path, "is not a BC7 texture"));
    }
    if blocks.len() % 16 != 0 || bc7_len(field(16), field(12), field(28)) != Some(blocks.len()) {
        return Err(gears_unsupported(
            path,
            "does not hold the mip levels its header lists",
        ));
    }
    let mut out = bytes.to_vec();
    out[DX10_DDS_HEADER_LEN..]
        .as_chunks_mut::<16>()
        .0
        .fill(TRANSPARENT_BC7_BLOCK);
    Ok(out)
}

fn blank_texture_preview(path: &str, bytes: &[u8]) -> Result<Vec<u8>> {
    let Some((header, pixels)) = bytes.split_at_checked(PREVIEW_AT + DDS_HEADER_LEN) else {
        return Err(gears_unsupported(path, "no longer describes a BC7 texture"));
    };
    let field = |at| le_u32(header, at);
    // The game's prefix: version, width, height, mips, format code, preview length, .dds length.
    let (version, width, height, mips) = (field(0), field(4), field(8), field(12));
    let (preview_len, dds_len) = (field(20) as usize, field(24) as usize);
    let describes_texture = version == 3
        && preview_len == bytes.len() - PREVIEW_AT
        && bc7_len(width, height, mips)
            .and_then(|len| len.checked_add(DX10_DDS_HEADER_LEN))
            .is_some_and(|len| len == dds_len);
    if !describes_texture {
        return Err(gears_unsupported(path, "no longer describes a BC7 texture"));
    }
    let preview = |at| field(PREVIEW_AT + at);
    let (preview_height, preview_width, preview_mips) = (preview(12), preview(16), preview(28));
    let is_rgba = &header[PREVIEW_AT..PREVIEW_AT + 4] == b"DDS "
        && preview(4) == 124
        && preview_width.checked_mul(4) == Some(preview(20))
        && preview(76) == 32
        && preview(80) == 0x41
        && preview(84) == 0
        && preview(88) == 32
        && (0..4).all(|mask| preview(92 + 4 * mask) == RGBA_MASKS[mask]);
    let is_last_mips = mips.checked_sub(preview_mips).is_some_and(|skipped| {
        let level = |size: u32| size.checked_shr(skipped).unwrap_or(0).max(1);
        level(width) == preview_width && level(height) == preview_height
    });
    if !is_rgba
        || !is_last_mips
        || rgba_len(preview_width, preview_height, preview_mips) != Some(pixels.len())
    {
        return Err(gears_unsupported(
            path,
            "no longer holds an uncompressed preview of the texture",
        ));
    }
    let mut out = bytes.to_vec();
    out[PREVIEW_AT + DDS_HEADER_LEN..].fill(0);
    Ok(out)
}

fn le_u32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn bc7_len(width: u32, height: u32, mips: u32) -> Option<usize> {
    mip_chain_len(width, height, mips, |width, height| {
        width.div_ceil(4) * height.div_ceil(4) * 16
    })
}

fn rgba_len(width: u32, height: u32, mips: u32) -> Option<usize> {
    mip_chain_len(width, height, mips, |width, height| width * height * 4)
}

fn mip_chain_len(
    width: u32,
    height: u32,
    mips: u32,
    level_len: impl Fn(u128, u128) -> u128,
) -> Option<usize> {
    let levels = width.max(height).bit_width();
    if width == 0 || height == 0 || mips == 0 || mips > levels {
        return None;
    }
    let total: u128 = (0..mips)
        .map(|level| {
            level_len(
                u128::from((width >> level).max(1)),
                u128::from((height >> level).max(1)),
            )
        })
        .sum();
    usize::try_from(total).ok()
}

fn ui_block(lines: &[&str], at: usize) -> Option<(usize, usize)> {
    let mut depth = 0usize;
    let mut start = None;
    for (index, line) in lines[..at].iter().enumerate().rev() {
        match ui_keyword(line) {
            Some("end") => depth += 1,
            Some("begin" | "template") if depth == 0 => {
                start = Some(index);
                break;
            }
            Some("begin" | "template") => depth -= 1,
            _ => {}
        }
    }
    let mut depth = 0usize;
    for (index, line) in lines.iter().enumerate().skip(at + 1) {
        match ui_keyword(line) {
            Some("begin" | "template") => depth += 1,
            Some("end") if depth == 0 => return Some((start?, index)),
            Some("end") => depth -= 1,
            _ => {}
        }
    }
    None
}

fn ui_keyword(line: &str) -> Option<&str> {
    line.split_whitespace()
        .next()
        .filter(|word| matches!(*word, "begin" | "template" | "end"))
}

fn ui_property(line: &str) -> Option<(&str, &str)> {
    let (key, value) = line.split_once('=')?;
    Some((key.trim(), value.split_once(';')?.0.trim()))
}

fn indent(line: &str) -> &str {
    &line[..line.len() - line.trim_start().len()]
}

/// Stubs every function body so lighting and post-processing output nothing.
/// The UI is drawn afterwards and stays visible.
fn black_screen(bytes: &[u8]) -> Result<Vec<u8>> {
    let text = String::from_utf8_lossy(bytes).into_owned();
    let mut out = String::with_capacity(text.len());
    let mut pos = 0;
    while let Some(found) = HLSL_FUNCTION_RE.captures(&text[pos..]) {
        let signature_end = pos + found.get(0).expect("group 0 always exists").end();
        // Forward declarations are copied through instead of matching the next body.
        let body = function_body_open(&text, signature_end)
            .and_then(|open| find_matching_brace(&text, open).map(|close| (open, close)));
        let Some((open, close)) = body else {
            out.push_str(&text[pos..signature_end]);
            pos = signature_end;
            continue;
        };
        out.push_str(&text[pos..open]);
        out.push_str(hlsl_stub(&found[1]));
        pos = close + 1;
    }
    out.push_str(&text[pos..]);
    Ok(out.into_bytes())
}

fn function_body_open(text: &str, from: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut semantic_seen = false;
    let mut i = from;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => return Some(i),
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                i += text[i..].find('\n')?;
            }
            b if b.is_ascii_whitespace() => {}
            b':' if !semantic_seen => semantic_seen = true,
            b if semantic_seen && (b.is_ascii_alphanumeric() || b == b'_') => {}
            _ => return None,
        }
        i += 1;
    }
    None
}

fn hlsl_stub(return_type: &str) -> &'static str {
    match return_type {
        "float" => "{\n\treturn (float)0;\n}",
        "float2" => "{\n\treturn (float2)0;\n}",
        "float3" => "{\n\treturn (float3)0;\n}",
        "float4" => "{\n\treturn (float4)0;\n}",
        "float2x2" => "{\n\treturn (float2x2)0;\n}",
        "float3x3" => "{\n\treturn (float3x3)0;\n}",
        "float4x4" => "{\n\treturn (float4x4)0;\n}",
        // screenspaceshadows.hlsl: report "fully lit" instead of computing.
        "OutPixel" => {
            "{\tOutPixel res;\r\n\tres.shadowmap_data = float4(1.0f, 1.0f, 1.0f, 1.0f);\r\n\treturn res;\n}"
        }
        _ => "{ }",
    }
}

fn stats_block_body_start(lines: &[String]) -> Option<usize> {
    let stats = lines.iter().position(|line| line.trim() == "Stats")?;
    let brace = lines[stats + 1..]
        .iter()
        .position(|line| line.trim() == "{")?;
    Some(stats + 1 + brace + 1)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn camera_removes_function_calls() {
        let input = encode_utf16_bom("foo = 1;\ncontroller.CreateCameraPanNode(1, (2));\nbar = 2;");
        let out = String::from_utf16(
            &camera("metadata/x.ot", &input, 2.4)
                .unwrap()
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect::<Vec<_>>(),
        )
        .unwrap();
        assert!(!out.contains("CreateCameraPanNode"));
        assert!(out.contains("bar = 2"));
    }

    const ENV: &str = r#"{
"fog": { "density": 1.0 },
"screenspace_fog": {},
"area": {},
"effect_spawner": {},
"post_processing": {},
"directional_light": {},
"player_light": {},
"environment_mapping": {},
"global_illumination": {},
"rain_intensity": 1.0,
"clouds_intensity": 0.5,
"shadows_enabled": true
}"#;

    fn legacy_env_particles(text: &str) -> String {
        let mut text = text.to_string();
        for (from, to) in [
            ("\"area\"", "\"xrea\""),
            ("\"fog\"", "\"xog\""),
            ("\"screenspace_fog\"", "\"xcreenspace_fog\""),
            ("\"effect_spawner\"", "\"xffect_spawner\""),
        ] {
            text = text.replace(from, to);
        }
        text = RAIN_INTENSITY_RE
            .replace_all(&text, "${1}0.0${3}")
            .into_owned();
        CLOUDS_INTENSITY_RE
            .replace_all(&text, "${1}0.0${3}")
            .into_owned()
    }

    fn atmosphere_with(layers: &[&str]) -> String {
        let mut options = PatchOptions::new();
        for option in super::super::catalog::patch_options(PatchId::Atmosphere) {
            options.set(
                PatchId::Atmosphere,
                option.key,
                layers.contains(&option.key),
            );
        }
        let ctx = TransformCtx {
            options: &options,
            ..TransformCtx::default()
        };
        let out = transform(
            PatchId::Atmosphere,
            "metadata/environmentsettings/test.env",
            &encode_utf16_bom(ENV),
            ctx,
        )
        .unwrap();
        decode_utf16(&out).unwrap()
    }

    #[test]
    fn atmosphere_with_every_layer_matches_legacy_env_particles() {
        let out = transform(
            PatchId::Atmosphere,
            "metadata/environmentsettings/test.env",
            &encode_utf16_bom(ENV),
            TransformCtx::default(),
        )
        .unwrap();
        assert_eq!(decode_utf16(&out).unwrap(), legacy_env_particles(ENV));
    }

    #[test]
    fn atmosphere_single_layers_match_legacy_weather_patches() {
        assert_eq!(atmosphere_with(&["fog"]), ENV.replace("\"fog\"", "\"xog\""));
        assert_eq!(
            atmosphere_with(&["rain"]),
            ENV.replace("\"rain_intensity\": 1.0", "\"rain_intensity\": 0.0")
        );
        assert_eq!(
            atmosphere_with(&["clouds"]),
            ENV.replace("\"clouds_intensity\": 0.5", "\"clouds_intensity\": 0.0")
        );
    }

    #[test]
    fn light_disables_only_enabled_layers() {
        let mut options = PatchOptions::new();
        options.set(PatchId::Light, "player_light", false);
        let ctx = TransformCtx {
            options: &options,
            ..TransformCtx::default()
        };
        let out = transform(
            PatchId::Light,
            "metadata/environmentsettings/test.env",
            &encode_utf16_bom(ENV),
            ctx,
        )
        .unwrap();
        let text = decode_utf16(&out).unwrap();
        assert!(text.contains("\"xirectional_light\""));
        assert!(text.contains("\"player_light\""));
        assert!(text.contains("\"xnvironment_mapping\""));
        assert!(text.contains("\"xlobal_illumination\""));
    }

    const UBER: &str = "uint dof_enable;\r\nuint desaturation_enable;\r\nuint vignette_enable;\r\nTEXTURE2D_DECL( bloom_sampler );\r\nfloat4 ApplyBloom(float4 colour)\r\n{\r\n\tfloat3 bloom = SAMPLE_TEX2DLOD( bloom_sampler, SamplerLinearClampNoBias, float4(uv, 0.0f, 0.0f )).rgb;\r\n\tcolour.rgb = (colour.rgb * original_intensity + bloom);\r\n\treturn colour;\r\n}\r\nfloat4 main() {\r\n\tif ( dof_enable )\r\n\t{ blur(); }\r\n\tif( desaturation_enable )\r\n\t{ grey(); }\r\n\tif( vignette_enable )\r\n\t{ edge(); }\r\n\treturn c;\r\n}\r\n";

    #[test]
    fn post_process_switches_off_selected_filters() {
        let mut options = PatchOptions::new();
        options.set(PatchId::PostProcess, "desaturation", false);
        let ctx = TransformCtx {
            options: &options,
            ..TransformCtx::default()
        };
        let out = transform(
            PatchId::PostProcess,
            "shaders/postprocessuber.hlsl",
            UBER.as_bytes(),
            ctx,
        )
        .unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("if( 0 )\r\n\t{ blur(); }"));
        assert!(text.contains("if( desaturation_enable )"));
        assert!(text.contains("if( 0 )\r\n\t{ edge(); }"));
    }

    #[test]
    fn post_process_matches_reformatted_conditions_and_rejects_missing_switches() {
        let path = "shaders/postprocessuber.hlsl";
        let ctx = TransformCtx::default();
        let spaced = UBER.replace("if( vignette_enable )", "if (vignette_enable)");
        let out = transform(PatchId::PostProcess, path, spaced.as_bytes(), ctx).unwrap();
        assert!(
            !String::from_utf8(out)
                .unwrap()
                .contains("(vignette_enable)")
        );

        let changed = UBER.replace("if( vignette_enable )", "if( vignette_enable && x )");
        assert!(transform(PatchId::PostProcess, path, changed.as_bytes(), ctx).is_err());

        let removed = UBER.replace("vignette_enable", "edge_enable");
        assert!(transform(PatchId::PostProcess, path, removed.as_bytes(), ctx).is_err());
    }

    #[test]
    fn post_process_removes_bloom_unless_unchecked() {
        let path = "shaders/postprocessuber.hlsl";
        let ctx = TransformCtx::default();
        let out = transform(PatchId::PostProcess, path, UBER.as_bytes(), ctx).unwrap();
        let text = String::from_utf8(out.clone()).unwrap();
        assert!(text.contains("\tfloat3 bloom = (float3)0;\r\n"));
        assert!(text.contains("original_intensity + bloom"));
        assert_eq!(text.matches("bloom_sampler").count(), 1);
        assert_eq!(
            transform(PatchId::PostProcess, path, &out, ctx).unwrap(),
            out
        );

        let mut options = PatchOptions::new();
        options.set(PatchId::PostProcess, "bloom", false);
        let ctx = TransformCtx {
            options: &options,
            ..TransformCtx::default()
        };
        let out = transform(PatchId::PostProcess, path, UBER.as_bytes(), ctx).unwrap();
        assert!(
            String::from_utf8(out)
                .unwrap()
                .contains("SAMPLE_TEX2DLOD( bloom_sampler")
        );

        let changed = UBER.replace(
            "SAMPLE_TEX2DLOD( bloom_sampler",
            "LOAD_TEX2D( bloom_sampler",
        );
        let ctx = TransformCtx::default();
        assert!(transform(PatchId::PostProcess, path, changed.as_bytes(), ctx).is_err());

        let spaced = UBER
            .replace("SAMPLE_TEX2DLOD(", "SAMPLE_TEX2DLOD (")
            .replace("TEXTURE2D_DECL(", "TEXTURE2D_DECL (");
        let out = transform(PatchId::PostProcess, path, spaced.as_bytes(), ctx).unwrap();
        assert!(
            String::from_utf8(out.clone())
                .unwrap()
                .contains("\tfloat3 bloom = (float3)0;\r\n")
        );
        assert_eq!(
            transform(PatchId::PostProcess, path, &out, ctx).unwrap(),
            out
        );
    }

    #[test]
    fn post_process_and_black_screen_compose_in_either_order() {
        let path = "shaders/postprocessuber.hlsl";
        let ctx = TransformCtx::default();
        let black = transform(PatchId::BlackScreen, path, UBER.as_bytes(), ctx).unwrap();
        let black_then_post = transform(PatchId::PostProcess, path, &black, ctx).unwrap();
        assert_eq!(black_then_post, black);

        let post = transform(PatchId::PostProcess, path, UBER.as_bytes(), ctx).unwrap();
        let post_then_black = transform(PatchId::BlackScreen, path, &post, ctx).unwrap();
        assert_eq!(post_then_black, black);
    }

    #[test]
    fn minimap_default_style_matches_the_fixed_patch() {
        let blending = "\tfloat4 walkable_color = float4(1.0f, 1.0f, 1.0f, 0.01f);\r\n";
        let out = transform(
            PatchId::Minimap,
            "shaders/minimap_blending_pixel.hlsl",
            blending.as_bytes(),
            TransformCtx::default(),
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "\tfloat4 walkable_color = float4(0.0f, 0.0f, 0.0f, 0.3f);\r\n"
        );
    }

    #[test]
    fn protected_particle_and_effect_paths_are_unchanged() {
        let particle_input = encode_utf16_bom("keep particle");
        let particle = particles(
            "metadata/particles/monster_effects/league_legion/rewardsystem/foo.pet",
            &particle_input,
        )
        .unwrap();
        assert_eq!(particle, particle_input);

        let effect_input = encode_utf16_bom("client\n{\n  ParticleEffects\n  {\n  }\n}");
        let effect = effects(
            "metadata/effects/spells/monsters_effects/atlasofworldsbosses/foo.aoc",
            &effect_input,
            None,
        )
        .unwrap();
        assert_eq!(effect, effect_input);
    }

    #[test]
    fn effect_skill_levels_control_strip_behavior() {
        use super::super::effect_skills::EffectSkillOverride;

        let filter = EffectsFilter::new(
            &[EffectSkillOverride {
                folder: "fireball".to_string(),
                level: EffectLevel::Full,
            }],
            Default::default(),
        )
        .unwrap();
        let filter = Some(&filter);

        // Unlisted folders strip .ao/.aoc exactly like the default Reduced level.
        let anim = encode_utf16_bom(
            "client\r\n{\r\n\tParticleEffects\r\n\t{\r\n\t}\r\n\tSoundEvents\r\n\t{\r\n\t}\r\n}",
        );
        let herald_ao = "metadata/effects/spells/cold_herald_of_ice/ao/ice_explosion.ao";
        let reduced_ao = effects(herald_ao, &anim, filter).unwrap();
        assert_eq!(reduced_ao, effects(herald_ao, &anim, None).unwrap());
        assert_ne!(reduced_ao, anim);

        // Full also passes .ao candidates collected by SkillSounds.
        assert_eq!(
            effects(
                "metadata/effects/spells/fireball/fireball.ao",
                &anim,
                filter
            )
            .unwrap(),
            anim
        );

        // Without a filter (or at Reduced) non-anim files are never touched.
        let data = encode_utf16_bom("some effect data");
        assert_eq!(
            effects(
                "metadata/effects/spells/fireball/fx/impact.pet",
                &data,
                None
            )
            .unwrap(),
            data
        );
        assert_eq!(
            effects(
                "metadata/effects/spells/monsters_effects/league_ultimatum/mechanics/fx/arena_limit.pet",
                &data,
                filter
            )
            .unwrap(),
            data
        );
    }

    #[test]
    fn sound_transform_reproduces_captured_output_byte_for_byte() {
        // Real shape: the SoundEvents body holds JSON with its own braces.
        let before = "version 3\r\nextends \"Metadata/Parent\"\r\n\r\nclient\r\n{\r\n\t\
ParticleEffects\r\n\t{\r\n\t\tanimations = '[\n\t\t\t{\n\t\t\t\t\"name\": \"once\"\n\t\t\t}\n\t\t]'\r\n\t}\r\n\t\r\n\t\
SoundEvents\r\n\t{\r\n\t\tanimations = '[\n\t\t\t{\n\t\t\t\t\"type\": \"SoundEventType\",\n\t\t\t\t\"filename\": \"Audio/x\"\n\t\t\t}\n\t\t]'\r\n\t}\r\n}";
        let after = "version 3\r\nextends \"Metadata/Parent\"\r\n\r\nclient\r\n{\r\n\t\
ParticleEffects\r\n\t{\r\n\t\tanimations = '[\n\t\t\t{\n\t\t\t\t\"name\": \"once\"\n\t\t\t}\n\t\t]'\r\n\t}\r\n\t\r\n\t\
SoundEvents {}\r\n}";

        let out = transform(
            PatchId::SkillSounds,
            "metadata/effects/spells/absolution_blast/aoe_explosion_01.ao",
            &encode_utf16_bom(before),
            TransformCtx::default(),
        )
        .unwrap();

        assert_eq!(out, encode_utf16_bom(after));
        // ParticleEffects (which also references external files) is untouched.
        assert!(decode_utf16(&out).unwrap().contains("\"name\": \"once\""));
    }

    #[test]
    fn sound_transform_empties_sound_blocks_and_preserves_structure() {
        let input = encode_utf16_bom(
            "version 3\nclient\n{\n\tSoundEvents\n\t{\n\t\tanimations = 'aaa'\n\t}\n\tSoundParams\n\t{\n\t\tanimations = 'bbb'\n\t}\n\tAnimatedRender\n\t{\n\t\tkeep = true\n\t}\n}",
        );
        let out = transform(
            PatchId::DisableSounds,
            "metadata/effects/spells/fireball/fireball.ao",
            &input,
            TransformCtx::default(),
        )
        .unwrap();
        let text = decode_utf16(&out).unwrap();

        assert!(text.contains("SoundEvents {}"));
        assert!(text.contains("SoundParams {}"));
        assert!(!text.contains("aaa"));
        assert!(!text.contains("bbb"));
        assert!(text.contains("keep = true"));
        assert_eq!(text.matches('{').count(), text.matches('}').count());
    }

    #[test]
    fn mtx_soft_empties_effect_data_files_and_leaves_anim_files_alone() {
        let stuff = encode_utf16_bom("stuff");
        let epk = transform(
            PatchId::MtxSoft,
            "metadata/effects/microtransactions/wings/angel/angel.epk",
            &stuff,
            TransformCtx::default(),
        )
        .unwrap();
        assert_eq!(epk, vec![0xff, 0xfe]);
        for ext in ["pet", "trl"] {
            let out = transform(
                PatchId::MtxSoft,
                &format!("metadata/effects/microtransactions/wings/angel/angel.{ext}"),
                &stuff,
                TransformCtx::default(),
            )
            .unwrap();
            assert_eq!(out, encode_utf16_bom("0"));
        }
        let ao_in = encode_utf16_bom("version 3\nclient\n{\n}");
        let ao = transform(
            PatchId::MtxSoft,
            "metadata/effects/microtransactions/wings/angel/angel.ao",
            &ao_in,
            TransformCtx::default(),
        )
        .unwrap();
        assert_eq!(ao, ao_in);
    }

    #[test]
    fn mtx_soft_leaves_kept_files_alone() {
        let kept = "metadata/effects/microtransactions/misc/uniques/berekthetaming/fx/fire.pet";
        let other = "metadata/effects/microtransactions/misc/uniques/other/fx/fire.pet";
        let stuff = encode_utf16_bom("particle data");
        let filter = EffectsFilter::new(&[], [kept.to_string()].into()).unwrap();
        let ctx = TransformCtx {
            effects: Some(&filter),
            ..TransformCtx::default()
        };

        assert_eq!(
            transform(PatchId::MtxSoft, kept, &stuff, ctx).unwrap(),
            stuff
        );
        assert_eq!(
            transform(PatchId::MtxSoft, other, &stuff, ctx).unwrap(),
            encode_utf16_bom("0")
        );
    }

    #[test]
    fn mtx_soft_keeps_town_portals_unless_the_option_is_on() {
        let stuff = encode_utf16_bom("stuff");
        let path = "Metadata/Effects/Microtransactions/Town_Portals/miseryportal/fx/open.pet";
        let kept = transform(PatchId::MtxSoft, path, &stuff, TransformCtx::default()).unwrap();
        assert_eq!(kept, stuff);

        let mut options = PatchOptions::new();
        options.set(PatchId::MtxSoft, "town_portals", true);
        let ctx = TransformCtx {
            options: &options,
            ..TransformCtx::default()
        };
        let stripped = transform(PatchId::MtxSoft, path, &stuff, ctx).unwrap();
        assert_eq!(stripped, encode_utf16_bom("0"));
    }

    #[test]
    fn monster_hp_bar_inserts_stats_after_drop_slots_anchor() {
        let input = encode_utf16_bom(
            "version 2\r\nextends \"Metadata/Base\"\r\n\r\nStats\r\n{\r\n\titem_drop_slots = 1\r\n\tset_monster_scale = 100\r\n}",
        );
        let out = transform(
            PatchId::MonsterHpBar,
            "metadata/monsters/monster.ot",
            &input,
            TransformCtx::default(),
        )
        .unwrap();

        let expected = encode_utf16_bom(
            "version 2\r\nextends \"Metadata/Base\"\r\n\r\nStats\r\n{\r\n\titem_drop_slots = 1\r\n\tbase_maximum_energy_shield = 1\r\n\tbase_maximum_life = 1\r\n\tset_monster_scale = 100\r\n}",
        );
        assert_eq!(out, expected);

        let again = transform(
            PatchId::MonsterHpBar,
            "metadata/monsters/monster.ot",
            &out,
            TransformCtx::default(),
        )
        .unwrap();
        assert_eq!(again, out);
    }

    #[test]
    fn monster_hp_bar_falls_back_to_stats_block_when_anchor_is_missing() {
        let input =
            encode_utf16_bom("version 2\r\n\r\nStats\r\n{\r\n\tset_monster_scale = 100\r\n}");
        let out = transform(
            PatchId::MonsterHpBar,
            "metadata/monsters/monster.ot",
            &input,
            TransformCtx::default(),
        )
        .unwrap();
        let text = decode_utf16(&out).unwrap();
        assert!(text.contains(
            "Stats\r\n{\r\n\tbase_maximum_energy_shield = 1\r\n\tbase_maximum_life = 1\r\n\tset_monster_scale = 100"
        ));

        // No anchor and no Stats block: leave the file untouched.
        let bare = encode_utf16_bom("version 2\r\nextends \"Metadata/Base\"");
        let untouched = transform(
            PatchId::MonsterHpBar,
            "metadata/monsters/monster.ot",
            &bare,
            TransformCtx::default(),
        )
        .unwrap();
        assert_eq!(untouched, bare);
    }

    pub(crate) const AREA_LOADING_SCREEN: &str = "\r\n<DEFINITIONS>\r\n\r\nbegin Frame\r\n\tbackground_colour = Colours.Black;\r\nend\r\n\r\nbegin Picture\r\n\tid = loading_screen_area_image;\r\n\tfloat = center;\r\nend\r\n\r\nbegin Label\r\n\tid = loading_screen_tip_label;\r\n\tfont = Fonts.Large;\r\nend\r\n\r\nbegin Label\r\n\tid = loading_screen_area_name;\r\n\tfont_size = 60;\r\nend\r\n";
    const ART: &str = "loading_screen_area_image";
    const TIP: &str = "loading_screen_tip_label";
    const AREA_NAME: &str = "loading_screen_area_name";

    fn loading_screen_with(text: &str, hide: &[&str]) -> Result<Vec<u8>> {
        let mut options = PatchOptions::new();
        for key in hide {
            options.set(PatchId::LoadingScreen, key, true);
        }
        let ctx = TransformCtx {
            options: &options,
            ..TransformCtx::default()
        };
        transform(
            PatchId::LoadingScreen,
            "metadata/ui/loadingstate/arealoadingscreen.ui",
            &encode_utf16_bom(text),
            ctx,
        )
    }

    fn hidden(text: &str, ids: &[&str]) -> String {
        let mut text = text.to_string();
        for id in ids {
            text = text.replace(
                &format!("\tid = {id};\r\n"),
                &format!("\tid = {id};\r\n\tvisible = false;\r\n"),
            );
        }
        text
    }

    #[test]
    fn loading_screen_hides_only_the_art_by_default() {
        let out = transform(
            PatchId::LoadingScreen,
            "metadata/ui/loadingstate/arealoadingscreen.ui",
            &encode_utf16_bom(AREA_LOADING_SCREEN),
            TransformCtx::default(),
        )
        .unwrap();
        assert_eq!(out, encode_utf16_bom(&hidden(AREA_LOADING_SCREEN, &[ART])));
    }

    #[test]
    fn loading_screen_hides_the_checked_text() {
        for (hide, ids) in [
            (&["tip"][..], &[ART, TIP][..]),
            (&["area_name"], &[ART, AREA_NAME]),
            (&["tip", "area_name"], &[ART, TIP, AREA_NAME]),
            (&["gears"], &[ART]),
        ] {
            let out = loading_screen_with(AREA_LOADING_SCREEN, hide).unwrap();
            assert_eq!(
                decode_utf16(&out).unwrap(),
                hidden(AREA_LOADING_SCREEN, ids),
                "{hide:?}"
            );
        }
    }

    #[test]
    fn loading_screen_sets_visible_once() {
        let both = ["tip", "area_name"];
        let once = loading_screen_with(AREA_LOADING_SCREEN, &both).unwrap();
        let twice = loading_screen_with(&decode_utf16(&once).unwrap(), &both).unwrap();
        assert_eq!(twice, once);

        let shown = AREA_LOADING_SCREEN.replace(
            "\tfloat = center;\r\n",
            "\tfloat = center;\r\n\tvisible = true;\r\n",
        );
        let out = decode_utf16(&loading_screen_with(&shown, &[]).unwrap()).unwrap();
        assert!(!out.contains("visible = true;"), "{out}");
        assert_eq!(out.matches("visible = false;").count(), 1, "{out}");
        assert!(
            out.contains("\tfloat = center;\r\n\tvisible = false;\r\nend"),
            "{out}"
        );

        let nested = AREA_LOADING_SCREEN.replace(
            "\tfloat = center;\r\n",
            "\tfloat = center;\r\n\tplay_when_fully_visible = true;\r\n\tbegin Label\r\n\t\tvisible = false;\r\n\tend\r\n",
        );
        let out = decode_utf16(&loading_screen_with(&nested, &[]).unwrap()).unwrap();
        assert!(out.contains(&format!("\tid = {ART};\r\n\tvisible = false;\r\n")));
        assert!(out.contains("\tplay_when_fully_visible = true;\r\n\tbegin Label\r\n\t\tvisible = false;\r\n\tend\r\nend"));
        assert_eq!(out.matches("visible = false;").count(), 2, "{out}");
    }

    #[test]
    fn loading_screen_fails_only_for_a_missing_element_it_hides() {
        let renamed = AREA_LOADING_SCREEN.replace(ART, "loading_screen_area_art");
        let err = loading_screen_with(&renamed, &[]).unwrap_err().to_string();
        assert!(err.contains(ART), "{err}");
        assert!(err.contains("not supported yet"), "{err}");
        assert!(!err.contains("Verify"), "{err}");

        let no_tip = AREA_LOADING_SCREEN.replace(&format!("\tid = {TIP};\r\n"), "");
        assert!(loading_screen_with(&no_tip, &["area_name"]).is_ok());
        assert!(loading_screen_with(&no_tip, &["tip"]).is_err());
    }

    #[test]
    fn loading_screen_needs_one_id_in_a_block_of_its_type() {
        let twice = AREA_LOADING_SCREEN.replace(
            "\tid = loading_screen_tip_label;\r\n",
            &format!("\tid = {ART};\r\n"),
        );
        assert!(loading_screen_with(&twice, &[]).is_err());

        let label = AREA_LOADING_SCREEN.replace("begin Picture", "begin Label");
        assert!(loading_screen_with(&label, &[]).is_err());

        let child = AREA_LOADING_SCREEN.replace(
            &format!("begin Picture\r\n\tid = {ART};\r\n"),
            &format!("begin Picture\r\n\tbegin Frame\r\n\t\tid = {ART};\r\n\tend\r\n"),
        );
        assert!(loading_screen_with(&child, &[]).is_err());

        let unclosed = AREA_LOADING_SCREEN.trim_end_matches("end\r\n");
        assert!(loading_screen_with(unclosed, &["area_name"]).is_err());

        let based = AREA_LOADING_SCREEN.replace("begin Picture", "begin Picture based on art");
        assert!(loading_screen_with(&based, &[]).is_ok());
    }

    #[test]
    fn loading_screen_ignores_commented_out_ids_and_blocks() {
        let old_picture = format!(
            "/*\r\nbegin Picture\r\n\tid = {ART};\r\n\tfloat = center;\r\nend\r\n*/\r\n//begin Picture\r\n//\tid = {ART};\r\n//end\r\n"
        );
        let with_old =
            |text: &str| text.replacen("begin Picture", &format!("{old_picture}begin Picture"), 1);
        let quoted = "\ttext = \"a /* b // c\";\r\n";
        let with_quote = |text: &str| {
            text.replacen(
                "\tfont = Fonts.Large;\r\n",
                &format!("\tfont = Fonts.Large;\r\n{quoted}"),
                1,
            )
        };
        let input = with_quote(&with_old(AREA_LOADING_SCREEN));
        let out = loading_screen_with(&input, &["tip"]).unwrap();
        let expected = with_quote(&with_old(&hidden(AREA_LOADING_SCREEN, &[ART, TIP])));
        assert_eq!(decode_utf16(&out).unwrap(), expected);

        let renamed = with_old(&AREA_LOADING_SCREEN.replace(ART, "loading_screen_area_art"));
        let err = loading_screen_with(&renamed, &[]).unwrap_err().to_string();
        assert!(
            err.contains(&format!("exactly one Picture with the id {ART}")),
            "{err}"
        );

        let inner = AREA_LOADING_SCREEN.replace(
            "\tfloat = center;\r\n",
            "\t/*\r\n\tbegin Frame\r\n\tend\r\n\tend\r\n\t*/\r\n\tvisible = true; // shown\r\n\tfloat = center;\r\n",
        );
        let out = decode_utf16(&loading_screen_with(&inner, &[]).unwrap()).unwrap();
        assert_eq!(
            out,
            inner.replace("\tvisible = true; // shown\r\n", "\tvisible = false;\r\n")
        );
    }

    const GEAR: &str = "art/textures/interface/2d/2dart/uiimages/common/loadingscreengear.dds";
    const GEAR_HEADER: &str =
        "art/textures/interface/2d/2dart/uiimages/common/4k/LoadingScreenGear.dds.header";

    fn put(bytes: &mut [u8], at: usize, value: u32) {
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn changed(bytes: &[u8], fields: &[(usize, u32)]) -> Vec<u8> {
        let mut bytes = bytes.to_vec();
        for &(at, value) in fields {
            put(&mut bytes, at, value);
        }
        bytes
    }

    fn gears(path: &str, bytes: &[u8]) -> Result<Vec<u8>> {
        transform(PatchId::LoadingScreen, path, bytes, TransformCtx::default())
    }

    /// 8x8 with 4 mips, so 4, 1, 1 and 1 blocks.
    pub(crate) fn gear_dds() -> Vec<u8> {
        let mut bytes = vec![0; 148];
        bytes[..4].copy_from_slice(b"DDS ");
        bytes[84..88].copy_from_slice(b"DX10");
        let fields = [
            (4, 124),
            (8, 0x2_1007),
            (12, 8),
            (16, 8),
            (24, 1),
            (28, 4),
            (76, 32),
            (80, 4),
            (108, 0x40_1008),
            (128, 98),
            (132, 3),
            (140, 1),
        ];
        let mut bytes = changed(&bytes, &fields);
        bytes.extend((0..7 * 16u8).map(|at| if at % 16 == 0 { 0x20 } else { at }));
        bytes
    }

    /// Prefix for the texture above, then its last 3 mips (4x4, 2x2, 1x1) as RGBA.
    pub(crate) fn gear_header() -> Vec<u8> {
        let mut bytes = vec![0; 28 + 128];
        bytes[28..32].copy_from_slice(b"DDS ");
        let prefix = [3, 8, 8, 4, 213, 212, 260];
        let mut fields: Vec<(usize, u32)> = prefix
            .into_iter()
            .enumerate()
            .map(|(at, value)| (4 * at, value))
            .collect();
        fields.extend(
            [
                (4, 124),
                (8, 0x2_100f),
                (12, 4),
                (16, 4),
                (20, 16),
                (24, 1),
                (28, 3),
                (76, 32),
                (80, 0x41),
                (88, 32),
                (92, 0xff),
                (96, 0xff00),
                (100, 0xff_0000),
                (104, 0xff00_0000),
                (108, 0x40_1008),
            ]
            .map(|(at, value)| (28 + at, value)),
        );
        let mut bytes = changed(&bytes, &fields);
        bytes.extend(1..=84u8);
        bytes
    }

    #[test]
    fn gears_texture_gets_transparent_bc7_blocks() {
        let dds = gear_dds();
        let out = gears(GEAR, &dds).unwrap();
        assert_eq!(out.len(), dds.len());
        assert_eq!(out[..148], dds[..148]);
        let (blocks, rest) = out[148..].as_chunks::<16>();
        assert_eq!((blocks.len(), rest.len()), (7, 0));
        assert!(blocks.iter().all(|block| *block == TRANSPARENT_BC7_BLOCK));
        assert_eq!(gears(GEAR, &out).unwrap(), out);

        let srgb = changed(&dds, &[(128, 99)]);
        assert_eq!(gears(GEAR, &srgb).unwrap()[148..], out[148..]);
    }

    #[test]
    fn gears_preview_gets_transparent_pixels() {
        let header = gear_header();
        let out = gears(GEAR_HEADER, &header).unwrap();
        assert_eq!(out.len(), header.len());
        assert_eq!(out[..156], header[..156]);
        assert!(out[156..].iter().all(|&byte| byte == 0));
        assert_eq!(gears(GEAR_HEADER, &out).unwrap(), out);
    }

    #[test]
    fn gears_texture_rejects_anything_but_bc7_with_its_mip_levels() {
        let dds = gear_dds();
        let cases = [
            ("magic", changed(&dds, &[(0, u32::from_le_bytes(*b"DDSX"))])),
            ("header size", changed(&dds, &[(4, 128)])),
            (
                "legacy format",
                changed(&dds, &[(84, u32::from_le_bytes(*b"DXT5"))]),
            ),
            ("BC1", changed(&dds, &[(128, 71)])),
            ("3D texture", changed(&dds, &[(132, 4)])),
            ("texture array", changed(&dds, &[(140, 2)])),
            ("more mips than the size allows", changed(&dds, &[(28, 5)])),
            ("no mips", changed(&dds, &[(28, 0)])),
            ("wider", changed(&dds, &[(16, 12)])),
            ("one block short", dds[..dds.len() - 16].to_vec()),
            ("one block extra", [&dds[..], &[0; 16]].concat()),
            ("cut inside a block", dds[..dds.len() - 1].to_vec()),
            ("header only", dds[..148].to_vec()),
            ("cut header", dds[..100].to_vec()),
        ];
        for (case, bytes) in cases {
            let err = gears(GEAR, &bytes).unwrap_err().to_string();
            assert!(err.starts_with(GEAR), "{case}: {err}");
            assert!(
                err.ends_with("This game version is not supported yet. Turn off Gears in \"Hide loading screen art\" or wait for a tiny-poe2smoother update"),
                "{case}: {err}"
            );
        }
    }

    #[test]
    fn gears_preview_rejects_anything_but_the_texture_last_mips_as_rgba() {
        let header = gear_header();
        let short = {
            let mut bytes = header[..header.len() - 4].to_vec();
            put(&mut bytes, 20, 208);
            bytes
        };
        let cases = [
            ("version", changed(&header, &[(0, 4)])),
            ("width", changed(&header, &[(4, 16)])),
            ("mips", changed(&header, &[(12, 3)])),
            ("preview length", changed(&header, &[(20, 211)])),
            (".dds length", changed(&header, &[(24, 276)])),
            (
                "preview magic",
                changed(&header, &[(28, u32::from_le_bytes(*b"DDSX"))]),
            ),
            ("preview header size", changed(&header, &[(32, 128)])),
            ("pitch", changed(&header, &[(48, 20)])),
            (
                "compressed",
                changed(&header, &[(108, 0x4), (112, u32::from_le_bytes(*b"DXT1"))]),
            ),
            ("24 bits", changed(&header, &[(116, 24)])),
            ("BGRA", changed(&header, &[(120, 0xff_0000), (128, 0xff)])),
            (
                "not a mip of the texture",
                changed(&header, &[(40, 2), (44, 2), (48, 8)]),
            ),
            ("preview mips", changed(&header, &[(56, 2)])),
            ("one pixel short", short),
            ("cut header", header[..100].to_vec()),
            ("empty", Vec::new()),
        ];
        for (case, bytes) in cases {
            let err = gears(GEAR_HEADER, &bytes).unwrap_err().to_string();
            assert!(err.starts_with(GEAR_HEADER), "{case}: {err}");
            assert!(
                err.contains("not supported yet. Turn off Gears"),
                "{case}: {err}"
            );
        }
    }

    #[test]
    fn black_screen_stubs_function_bodies_by_return_type() {
        // Shapes from real PoE2 shaders: nested braces, macro params, and a comment
        // before the body.
        let input = b"#include \"include/common.hlsl\"\n\nfloat3 ComputeLight(float3 normal, float3 dir)\n{\n\tif (dot(normal, dir) > 0.0f)\n\t{\n\t\treturn normal * dir;\n\t}\n\treturn (float3)0.5f;\n}\n\nfloat4 SampleEnv(uniform TEXTURECUBE_DECL(spec_tex), float3 dir)\n{\n\treturn SAMPLE_TEXCUBELOD(spec_tex, Sampler, float4(dir, 0.0f));\n}\n\nfloat SmithTerm(float alpha, float VdotN) // * VdotN * LdotN\n{\n\treturn alpha * VdotN;\n}\n\nvoid Accumulate(inout float4 total)\n{\n\ttotal += 1.0f;\n}\n";
        let out = transform(
            PatchId::BlackScreen,
            "shaders/include/lighting.hlsl",
            input,
            TransformCtx::default(),
        )
        .unwrap();

        let expected = "#include \"include/common.hlsl\"\n\nfloat3 ComputeLight(float3 normal, float3 dir)\n{\n\treturn (float3)0;\n}\n\nfloat4 SampleEnv(uniform TEXTURECUBE_DECL(spec_tex), float3 dir)\n{\n\treturn (float4)0;\n}\n\nfloat SmithTerm(float alpha, float VdotN) // * VdotN * LdotN\n{\n\treturn (float)0;\n}\n\nvoid Accumulate(inout float4 total)\n{ }\n";
        assert_eq!(String::from_utf8(out.clone()).unwrap(), expected);

        let again = transform(
            PatchId::BlackScreen,
            "shaders/include/lighting.hlsl",
            &out,
            TransformCtx::default(),
        )
        .unwrap();
        assert_eq!(again, out);
    }

    #[test]
    fn black_screen_stubs_outpixel_shader_and_skips_forward_declarations() {
        let input = b"float ShadowTerm(float3 pos);\n\nOutPixel main(InPixel input) : SV_Target\n{\n\tOutPixel res;\n\tres.shadowmap_data = ComputeShadows(input);\n\treturn res;\n}\n";
        let out = transform(
            PatchId::BlackScreen,
            "shaders/screenspaceshadows.hlsl",
            input,
            TransformCtx::default(),
        )
        .unwrap();
        let text = String::from_utf8(out).unwrap();

        // A forward declaration must not swallow the next function body.
        assert!(text.starts_with("float ShadowTerm(float3 pos);\n"));
        assert!(text.contains(
            "{\tOutPixel res;\r\n\tres.shadowmap_data = float4(1.0f, 1.0f, 1.0f, 1.0f);\r\n\treturn res;\n}"
        ));
        assert!(!text.contains("ComputeShadows"));
    }

    #[test]
    fn startup_scene_protection_matches_character_selection_anywhere_in_path() {
        let input = encode_utf16_bom("version 3\nclient\n{\n\tSoundEvents\n\t{\n\t\tx = 1\n\t}\n}");
        let out = transform(
            PatchId::DisableSounds,
            "metadata/effects/misc/CharacterSelection/gallows.ao",
            &input,
            TransformCtx::default(),
        )
        .unwrap();

        assert_eq!(out, input);
    }
}
