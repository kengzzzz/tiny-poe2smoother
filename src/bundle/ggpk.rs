use super::hashing::{hash_fnv1a, murmur2_32};
use crate::backup::GgpkBackupMeta;
use anyhow::{Context, Result, anyhow, bail};
use byteorder::{LittleEndian, ReadBytesExt, WriteBytesExt};
use std::collections::HashSet;
use std::fs;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::Path;

pub struct GgpkArchive {
    pub mmap: memmap2::Mmap,
    utf32_paths: bool,
}

impl GgpkArchive {
    pub fn from_file(path: &Path) -> Result<Self> {
        let file =
            fs::File::open(path).with_context(|| format!("failed to open {}", path.display()))?;
        let mmap = unsafe { memmap2::Mmap::map(&file) }
            .with_context(|| format!("failed to map {}", path.display()))?;
        if mmap.len() < 12 {
            bail!("{} is too small to be a GGPK archive", path.display());
        }
        let version = u32::from_le_bytes(mmap[8..12].try_into().expect("length checked"));
        // Versions 2 and 3 store UTF-16 names, 4 and newer store UTF-32.
        Ok(Self {
            mmap,
            utf32_paths: !matches!(version, 2 | 3),
        })
    }

    pub(super) fn use_utf32(&self) -> bool {
        self.utf32_paths
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct GgpkFileSpan {
    pub(super) begin: usize,
    pub(super) len: usize,
    pub(super) digest: [u8; 32],
}

pub(super) struct GgpkPatchPlan {
    pub(super) backup: GgpkBackupMeta,
    pub(super) append_bytes: Vec<u8>,
    pub(super) new_bundles2_offset: u64,
    /// Bytes the plan was built from, checked again right before the append.
    pub(super) unchanged: Vec<(u64, Vec<u8>)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct GgpkIndexIdentity {
    pub(super) bundles2_offset_pos: u64,
    pub(super) bundles2_offset: u64,
    pub(super) index_offset: u64,
    /// Size, tag, name length and stored digest of the index record.
    pub(super) index_header: [u8; 44],
}

pub(super) fn ggpk_index_identity(ggpk: &GgpkArchive) -> Result<GgpkIndexIdentity> {
    let bundles2 = ggpk_find_pdir(ggpk, "Bundles2")?.context("Bundles2 directory not found")?;
    let bundles2_offset_pos = bundles2
        .parent_offset_pos
        .context("Bundles2 has no parent pointer")?;
    let index_offset = bundles2
        .entries
        .iter()
        .find(|entry| entry.name.eq_ignore_ascii_case("_.index.bin"))
        .map(|entry| entry.offset)
        .context("Bundles2/_.index.bin is missing")?;
    let index_header = usize::try_from(index_offset)
        .ok()
        .and_then(|start| ggpk.mmap.get(start..start.checked_add(44)?))
        .and_then(|bytes| <[u8; 44]>::try_from(bytes).ok())
        .filter(|header| header[4..8] == *b"FILE")
        .context("Bundles2/_.index.bin is not a file")?;
    Ok(GgpkIndexIdentity {
        bundles2_offset_pos,
        bundles2_offset: bundles2.offset,
        index_offset,
        index_header,
    })
}

pub(super) fn ggpk_record_bytes(ggpk: &GgpkArchive, offset: u64) -> Option<&[u8]> {
    let (size, _) = record_header(ggpk.mmap.as_ref(), offset)?;
    let start = usize::try_from(offset).ok()?;
    ggpk.mmap
        .get(start..start.checked_add(usize::try_from(size).ok()?)?)
}

#[derive(Debug, Clone)]
pub(super) struct GgpkPdirRecord {
    pub(super) name: String,
    pub(super) offset: u64,
    pub(super) digest: [u8; 32],
    pub(super) entries: Vec<GgpkPdirEntry>,
    pub(super) parent_offset_pos: Option<u64>,
}

#[derive(Debug, Clone)]
pub(super) struct GgpkPdirEntry {
    pub(super) name: String,
    pub(super) name_hash: u32,
    pub(super) offset: u64,
}

pub(super) fn ggpk_find_file(ggpk: &GgpkArchive, wanted: &str) -> Result<Option<GgpkFileSpan>> {
    ggpk_find_record(ggpk, 0, "", wanted, &mut Vec::new())
}

pub(super) fn ggpk_find_pdir(ggpk: &GgpkArchive, wanted: &str) -> Result<Option<GgpkPdirRecord>> {
    ggpk_find_pdir_record(ggpk, 0, "", wanted, None, &mut Vec::new())
}

fn ggpk_find_pdir_record(
    ggpk: &GgpkArchive,
    offset: u64,
    base: &str,
    wanted: &str,
    parent_offset_pos: Option<u64>,
    ancestors: &mut Vec<u64>,
) -> Result<Option<GgpkPdirRecord>> {
    check_traversal_offset(ggpk, offset, ancestors)?;
    ancestors.push(offset);
    let mut cursor = Cursor::new(ggpk.mmap.as_ref());
    cursor.set_position(offset);

    let record_size = u64::from(cursor.read_u32::<LittleEndian>()?);
    let record_tag = read_ggpk_record_tag(&mut cursor)?;
    let result = (|| match record_tag.as_str() {
        "GGPK" => {
            let _version = cursor.read_u32::<LittleEndian>()?;
            let records = (record_size.saturating_sub(12)) / 8;
            for _ in 0..records {
                let child_offset_pos = cursor.position();
                let child_offset = cursor.read_u64::<LittleEndian>()?;
                if let Some(record) = ggpk_find_pdir_record(
                    ggpk,
                    child_offset,
                    base,
                    wanted,
                    Some(child_offset_pos),
                    ancestors,
                )? {
                    return Ok(Some(record));
                }
            }
            Ok(None)
        }
        "PDIR" => {
            let _name_length = cursor.read_u32::<LittleEndian>()?;
            let entries_len = cursor.read_u32::<LittleEndian>()?;
            let mut digest = [0u8; 32];
            cursor.read_exact(&mut digest)?;
            let name = read_ggpk_string(&mut cursor, ggpk.use_utf32())?;
            let path = join_ggpk_path(base, &name);
            if path == wanted {
                return Ok(Some(GgpkPdirRecord {
                    name,
                    offset,
                    digest,
                    entries: read_pdir_entries(
                        ggpk,
                        (cursor.position(), entries_len),
                        offset + record_size,
                    )?,
                    parent_offset_pos,
                }));
            }
            if !path_could_contain(&path, wanted) {
                return Ok(None);
            }

            let entries = (cursor.position(), entries_len);
            for (offset_pos, child_offset) in
                lookup_order(ggpk, entries, offset + record_size, &path, wanted)
            {
                if let Some(record) = ggpk_find_pdir_record(
                    ggpk,
                    child_offset,
                    &path,
                    wanted,
                    Some(offset_pos),
                    ancestors,
                )? {
                    return Ok(Some(record));
                }
            }
            Ok(None)
        }
        "FILE" | "FREE" => Ok(None),
        other => bail!("unsupported GGPK record type {other}"),
    })();
    ancestors.pop();
    result
}

/// Hash matches first, so a cold disk reads less. Capped by the record size.
fn lookup_order<'a>(
    ggpk: &'a GgpkArchive,
    entries: (u64, u32),
    record_end: u64,
    path: &str,
    wanted: &str,
) -> impl Iterator<Item = (u64, u64)> + 'a {
    let (entries_start, entries_len) = entries;
    let next = wanted
        .get(path.len()..)
        .unwrap_or_default()
        .trim_start_matches('/')
        .split('/')
        .next()
        .unwrap_or_default();
    let next_hash = ggpk_name_hash(next);
    let data: &[u8] = ggpk.mmap.as_ref();
    let room = record_end
        .min(data.len() as u64)
        .saturating_sub(entries_start)
        / 12;
    let entry = move |i: u64| {
        let at = (entries_start + i * 12) as usize;
        let hash = u32::from_le_bytes(data[at..at + 4].try_into().expect("12-byte entry"));
        let child = u64::from_le_bytes(data[at + 4..at + 12].try_into().expect("12-byte entry"));
        (hash, at as u64 + 4, child)
    };
    let pass = move |hit: bool| {
        (0..u64::from(entries_len).min(room))
            .map(entry)
            .filter(move |&(hash, _, _)| (hash == next_hash) == hit)
            .map(|(_, slot, child)| (slot, child))
    };
    pass(true).chain(pass(false))
}

fn read_pdir_entries(
    ggpk: &GgpkArchive,
    entries: (u64, u32),
    record_end: u64,
) -> Result<Vec<GgpkPdirEntry>> {
    let (entries_start, entries_len) = entries;
    if entries_start.saturating_add(u64::from(entries_len) * 12) > record_end {
        bail!("GGPK directory at {entries_start} lists more entries than it holds");
    }
    // A damaged size field can still pass the check above.
    let mut entries = Vec::with_capacity((entries_len as usize).min(4096));
    let mut entry = Cursor::new(ggpk.mmap.as_ref());
    entry.set_position(entries_start);
    for _ in 0..entries_len {
        let name_hash = entry.read_u32::<LittleEndian>()?;
        let offset = entry.read_u64::<LittleEndian>()?;
        entries.push(GgpkPdirEntry {
            name: ggpk_record_name(ggpk, offset)?,
            name_hash,
            offset,
        });
    }
    Ok(entries)
}

fn read_file_record(ggpk: &GgpkArchive, offset: u64) -> Result<(String, GgpkFileSpan)> {
    let mut cursor = Cursor::new(ggpk.mmap.as_ref());
    cursor.set_position(offset);
    let record_size = u64::from(cursor.read_u32::<LittleEndian>()?);
    if read_ggpk_record_tag(&mut cursor)? != "FILE" {
        bail!("GGPK record at {offset} is not a file");
    }
    let _name_length = cursor.read_u32::<LittleEndian>()?;
    let mut digest = [0u8; 32];
    cursor.read_exact(&mut digest)?;
    let name = read_ggpk_string(&mut cursor, ggpk.use_utf32())?;
    let data_start = cursor.position() as usize;
    let record_end = usize::try_from(offset + record_size)?;
    if record_end < data_start || record_end > ggpk.mmap.len() {
        bail!("GGPK file record {name} has invalid bounds");
    }
    Ok((
        name,
        GgpkFileSpan {
            begin: data_start,
            len: record_end - data_start,
            digest,
        },
    ))
}

pub(super) fn ggpk_pdir_at(ggpk: &GgpkArchive, offset: u64) -> Result<Option<GgpkPdirRecord>> {
    if offset
        .checked_add(16)
        .is_none_or(|end| end > ggpk.mmap.len() as u64)
    {
        return Ok(None);
    }
    let mut cursor = Cursor::new(ggpk.mmap.as_ref());
    cursor.set_position(offset);
    let record_size = u64::from(cursor.read_u32::<LittleEndian>()?);
    if read_ggpk_record_tag(&mut cursor)? != "PDIR" {
        return Ok(None);
    }
    let _name_length = cursor.read_u32::<LittleEndian>()?;
    let entries_len = cursor.read_u32::<LittleEndian>()?;
    let mut digest = [0u8; 32];
    cursor.read_exact(&mut digest)?;
    let name = read_ggpk_string(&mut cursor, ggpk.use_utf32())?;
    Ok(Some(GgpkPdirRecord {
        name,
        offset,
        digest,
        entries: read_pdir_entries(ggpk, (cursor.position(), entries_len), offset + record_size)?,
        parent_offset_pos: None,
    }))
}

pub(super) fn ggpk_file_at(ggpk: &GgpkArchive, offset: u64) -> Result<Option<GgpkFileSpan>> {
    if offset
        .checked_add(8)
        .is_none_or(|end| end > ggpk.mmap.len() as u64)
        || ggpk.mmap[offset as usize + 4..offset as usize + 8] != *b"FILE"
    {
        return Ok(None);
    }
    read_file_record(ggpk, offset).map(|(_, span)| Some(span))
}

const LOADING_VIDEO: &str = "Loading.bk2";

/// Where the name hash of Art/Videos/Loading.bk2 sits in the main Art, and whether Gears hid it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LoadingVideo {
    Shown(u64),
    Hidden(u64),
    Missing,
}

/// The game finds GGPK files by name hash, so Gears hides the video by lowering it by one.
pub(super) fn loading_video_hashes() -> Option<(u32, u32)> {
    let shown = ggpk_name_hash(LOADING_VIDEO);
    Some((shown, shown.checked_sub(1)?))
}

pub(super) fn ggpk_loading_video(ggpk: &GgpkArchive) -> LoadingVideo {
    let (Some((shown, hidden)), Some(videos)) = (loading_video_hashes(), main_videos(ggpk)) else {
        return LoadingVideo::Missing;
    };
    let is_video = |child: u64| {
        record_header(ggpk.mmap.as_ref(), child).is_some_and(|(_, tag)| &tag == b"FILE")
            && ggpk_record_name(ggpk, child)
                .is_ok_and(|name| name.eq_ignore_ascii_case(LOADING_VIDEO))
    };
    let mut with_shown = videos.iter().filter(|slot| slot.hash == shown);
    let mut hidden_videos = videos
        .iter()
        .filter(|slot| slot.hash == hidden && is_video(slot.child));
    match (
        with_shown.next(),
        with_shown.next(),
        hidden_videos.next(),
        hidden_videos.next(),
    ) {
        (None, _, Some(slot), None) => LoadingVideo::Hidden(slot.at),
        (Some(slot), None, None, None)
            if is_video(slot.child) && videos.iter().all(|other| other.hash != hidden) =>
        {
            LoadingVideo::Shown(slot.at)
        }
        _ => LoadingVideo::Missing,
    }
}

struct EntrySlot {
    hash: u32,
    child: u64,
    /// Offset of the name hash.
    at: u64,
}

/// 1.0 standalone files also hold a stale Art copy under another name hash, so only the hash picks.
fn main_videos(ggpk: &GgpkArchive) -> Option<Vec<EntrySlot>> {
    let root = header_children(ggpk.mmap.as_ref())
        .as_deref()
        .and_then(header_root)?;
    let (_, root) = pdir_slots(ggpk, root)?;
    let art = only_child_dir(ggpk, &root, "Art")?;
    only_child_dir(ggpk, &art, "Videos")
}

fn only_child_dir(ggpk: &GgpkArchive, slots: &[EntrySlot], name: &str) -> Option<Vec<EntrySlot>> {
    let hash = ggpk_name_hash(name);
    let mut hits = slots.iter().filter(|slot| slot.hash == hash);
    let (Some(slot), None) = (hits.next(), hits.next()) else {
        return None;
    };
    let (found, entries) = pdir_slots(ggpk, slot.child)?;
    found.eq_ignore_ascii_case(name).then_some(entries)
}

/// Reads only the entries, so a damaged sibling record can't hide the one we want.
fn pdir_slots(ggpk: &GgpkArchive, offset: u64) -> Option<(String, Vec<EntrySlot>)> {
    let data = ggpk.mmap.as_ref();
    let (size, tag) = record_header(data, offset)?;
    let end = offset.checked_add(size)?;
    if &tag != b"PDIR" || end > data.len() as u64 {
        return None;
    }
    let mut cursor = Cursor::new(data);
    cursor.set_position(offset + 12);
    let count = u64::from(cursor.read_u32::<LittleEndian>().ok()?);
    cursor.seek(SeekFrom::Current(32)).ok()?;
    let name = read_ggpk_string(&mut cursor, ggpk.use_utf32()).ok()?;
    let start = cursor.position();
    if start.checked_add(count * 12)? > end {
        return None;
    }
    let slots = (0..count)
        .map(|i| {
            let at = start + i * 12;
            Some(EntrySlot {
                hash: u32_at(data, at)?,
                child: u64_at(data, at + 4)?,
                at,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some((name, slots))
}

pub(super) fn is_generated_bundle(name: &str) -> bool {
    let (prefix, suffix) = ("tinypoe2smoother_", ".bundle.bin");
    name.len() >= prefix.len() + suffix.len()
        && name
            .get(..prefix.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
        && name
            .get(name.len() - suffix.len()..)
            .is_some_and(|end| end.eq_ignore_ascii_case(suffix))
}

fn record_header(data: &[u8], offset: u64) -> Option<(u64, [u8; 4])> {
    let start = usize::try_from(offset).ok()?;
    let bytes = data.get(start..start.checked_add(8)?)?;
    Some((
        u64::from(u32::from_le_bytes(bytes[..4].try_into().ok()?)),
        bytes[4..8].try_into().ok()?,
    ))
}

fn u32_at(data: &[u8], offset: u64) -> Option<u32> {
    let start = usize::try_from(offset).ok()?;
    Some(u32::from_le_bytes(
        data.get(start..start.checked_add(4)?)?.try_into().ok()?,
    ))
}

fn u64_at(data: &[u8], offset: u64) -> Option<u64> {
    let start = usize::try_from(offset).ok()?;
    Some(u64::from_le_bytes(
        data.get(start..start.checked_add(8)?)?.try_into().ok()?,
    ))
}

fn header_children(data: &[u8]) -> Option<Vec<(u64, u64, [u8; 4])>> {
    let (header_size, _) = record_header(data, 0)?;
    (0..header_size.saturating_sub(12) / 8)
        .map(|i| {
            let offset = u64_at(data, 12 + i * 8)?;
            let (size, tag) = record_header(data, offset)?;
            Some((offset, offset.saturating_add(size), tag))
        })
        .collect()
}

fn free_spans(data: &[u8]) -> Option<Vec<(u64, u64)>> {
    let mut next = header_children(data)?
        .into_iter()
        .find(|&(_, _, tag)| &tag == b"FREE")
        .map_or(0, |(offset, _, _)| offset);
    let mut spans = Vec::new();
    let mut seen = HashSet::new();
    while next != 0 {
        let (size, tag) = record_header(data, next)?;
        if &tag != b"FREE" || !seen.insert(next) {
            return None;
        }
        spans.push((next, next.saturating_add(size)));
        next = u64_at(data, next + 8)?;
    }
    Some(spans)
}

/// Also true when the FREE chain is broken.
pub(super) fn ggpk_records_freed(ggpk: &GgpkArchive, offsets: &[u64]) -> bool {
    let data = ggpk.mmap.as_ref();
    let Some(free) = free_spans(data) else {
        return true;
    };
    offsets.iter().any(|&offset| {
        record_header(data, offset).is_none_or(|(size, _)| {
            let end = offset.saturating_add(size);
            free.iter()
                .any(|&(free_start, free_end)| offset < free_end && free_start < end)
        })
    })
}

/// True when cutting at `meta.appended_start` could lose data.
pub(super) fn ggpk_tail_in_use(ggpk: &GgpkArchive, meta: &GgpkBackupMeta) -> bool {
    let cut = meta.appended_start;
    match our_tail(ggpk, meta) {
        Tail::Foreign => true,
        Tail::Ours => live_crosses(ggpk, cut),
        // A tool can append a live file inside the declared length of a record a killed Apply cut.
        Tail::Partial => live_crosses(ggpk, cut) || tree_reaches(ggpk, cut),
    }
}

enum Tail {
    Ours,
    /// Ours as far as it goes, but cut, zero-filled, or holding other data.
    Partial,
    Foreign,
}

struct OurRecord {
    tag: &'static [u8; 4],
    name: fn(&str) -> bool,
    digest: Option<[u8; 32]>,
    hash: Option<u64>,
}

fn our_records(meta: &GgpkBackupMeta) -> Vec<OurRecord> {
    let index = |name: &str| name.eq_ignore_ascii_case("_.index.bin");
    let bundles2 = OurRecord {
        tag: b"PDIR",
        name: |name| name == "Bundles2",
        digest: None,
        hash: None,
    };
    match meta.folders {
        None => vec![
            OurRecord {
                tag: b"FILE",
                name: index,
                digest: Some([0; 32]),
                hash: None,
            },
            OurRecord {
                tag: b"FILE",
                name: is_generated_bundle,
                digest: Some([0; 32]),
                hash: None,
            },
            bundles2,
        ],
        Some(folders) => vec![
            OurRecord {
                tag: b"FILE",
                name: index,
                digest: Some(folders.original_index_digest),
                hash: Some(folders.index_hash),
            },
            OurRecord {
                tag: b"FILE",
                name: is_generated_bundle,
                digest: Some([0; 32]),
                hash: Some(folders.bundle_hash),
            },
            OurRecord {
                tag: b"PDIR",
                name: |name| name.eq_ignore_ascii_case("Folders"),
                digest: None,
                hash: None,
            },
            bundles2,
        ],
    }
}

fn our_tail(ggpk: &GgpkArchive, meta: &GgpkBackupMeta) -> Tail {
    let data = ggpk.mmap.as_ref();
    let len = data.len() as u64;
    let mut offset = meta.appended_start;
    let mut hashes_match = true;
    for (position, record) in our_records(meta).iter().enumerate() {
        let rest = usize::try_from(offset)
            .ok()
            .and_then(|start| data.get(start..))
            .unwrap_or_default();
        if rest.iter().all(|&byte| byte == 0) {
            return Tail::Partial;
        }
        let Some((size, tag)) = record_header(data, offset) else {
            return if position == 0 {
                Tail::Foreign
            } else {
                Tail::Partial
            };
        };
        let end = offset.saturating_add(size);
        if &tag != record.tag || size < 8 || end > meta.appended_end {
            return Tail::Foreign;
        }
        // Only the bytes a cut left can be compared.
        if let Some(digest) = &record.digest
            && rest
                .get(12..)
                .unwrap_or_default()
                .iter()
                .zip(digest)
                .any(|(stored, ours)| stored != ours)
        {
            return Tail::Foreign;
        }
        let complete = end <= len;
        match ggpk_record_name(ggpk, offset) {
            Ok(name) if (record.name)(&name) => {}
            Ok(_) => return Tail::Foreign,
            Err(_) if complete => return Tail::Foreign,
            Err(_) => return Tail::Partial,
        }
        if !complete {
            return Tail::Partial;
        }
        if let Some(hash) = record.hash {
            let Ok(Some(span)) = ggpk_file_at(ggpk, offset) else {
                return Tail::Foreign;
            };
            hashes_match &= hash_fnv1a(&data[span.begin..span.begin + span.len]) == hash;
        }
        offset = end;
    }
    match (offset == len, hashes_match) {
        (true, true) => Tail::Ours,
        (true, false) => Tail::Partial,
        (false, _) => Tail::Foreign,
    }
}

fn header_root(children: &[(u64, u64, [u8; 4])]) -> Option<u64> {
    let mut pdirs = children.iter().filter(|&&(_, _, tag)| &tag == b"PDIR");
    let (Some(&(root, _, _)), None) = (pdirs.next(), pdirs.next()) else {
        return None;
    };
    Some(root)
}

/// Checks only the records Apply and Restore rewrite.
fn live_crosses(ggpk: &GgpkArchive, cut: u64) -> bool {
    let data = ggpk.mmap.as_ref();
    let crosses = |offset: u64| {
        offset >= cut
            || record_header(data, offset).is_none_or(|(size, _)| offset.saturating_add(size) > cut)
    };
    let any_crosses = |offset: u64| {
        ggpk_pdir_at(ggpk, offset)
            .ok()
            .flatten()
            .is_none_or(|pdir| pdir.entries.iter().any(|entry| crosses(entry.offset)))
    };

    let Some(children) = header_children(data) else {
        return true;
    };
    let Some(root) = header_root(&children) else {
        return true;
    };
    if children.iter().any(|&(_, end, _)| end > cut)
        || free_spans(data).is_none_or(|free| free.iter().any(|&(_, end)| end > cut))
    {
        return true;
    }
    let Some(root) = ggpk_pdir_at(ggpk, root).ok().flatten() else {
        return true;
    };
    if root.entries.iter().any(|entry| crosses(entry.offset)) {
        return true;
    }
    let mut bundles2 = root
        .entries
        .iter()
        .filter(|entry| entry.name == "Bundles2")
        .peekable();
    if bundles2.peek().is_none() {
        return true;
    }
    for entry in bundles2 {
        let Some(pdir) = ggpk_pdir_at(ggpk, entry.offset).ok().flatten() else {
            return true;
        };
        if pdir.entries.iter().any(|entry| {
            crosses(entry.offset)
                || (entry.name.eq_ignore_ascii_case("Folders") && any_crosses(entry.offset))
        }) {
            return true;
        }
    }
    false
}

/// Walks every directory the root reaches. Any error counts as in use.
fn tree_reaches(ggpk: &GgpkArchive, cut: u64) -> bool {
    let Some(root) = header_children(ggpk.mmap.as_ref())
        .as_deref()
        .and_then(header_root)
    else {
        return true;
    };
    pdir_reaches(ggpk, root, cut, &mut Vec::new(), &mut HashSet::new()).unwrap_or(true)
}

fn pdir_reaches(
    ggpk: &GgpkArchive,
    offset: u64,
    cut: u64,
    ancestors: &mut Vec<u64>,
    walked: &mut HashSet<u64>,
) -> Result<bool> {
    check_traversal_offset(ggpk, offset, ancestors)?;
    if !walked.insert(offset) {
        return Ok(false);
    }
    let data = ggpk.mmap.as_ref();
    let mut cursor = Cursor::new(data);
    cursor.set_position(offset);
    let size = u64::from(cursor.read_u32::<LittleEndian>()?);
    if read_ggpk_record_tag(&mut cursor)? != "PDIR" {
        bail!("GGPK record at {offset} is not a directory");
    }
    let end = offset.saturating_add(size);
    if offset >= cut || end > cut {
        return Ok(true);
    }
    let _name_length = cursor.read_u32::<LittleEndian>()?;
    let count = u64::from(cursor.read_u32::<LittleEndian>()?);
    cursor.seek(SeekFrom::Current(32))?;
    read_ggpk_string(&mut cursor, ggpk.use_utf32())?;
    let entries = cursor.position();
    if entries.saturating_add(count * 12) > end {
        bail!("GGPK directory at {offset} lists more entries than it holds");
    }
    ancestors.push(offset);
    let result = (|| {
        for slot in 0..count {
            let child = u64_at(data, entries + slot * 12 + 4)
                .context("GGPK directory entry is outside Content.ggpk")?;
            let (child_size, tag) = record_header(data, child)
                .with_context(|| format!("GGPK record offset {child} is outside Content.ggpk"))?;
            if child >= cut || child.saturating_add(child_size) > cut {
                return Ok(true);
            }
            match &tag {
                b"PDIR" => {
                    if pdir_reaches(ggpk, child, cut, ancestors, walked)? {
                        return Ok(true);
                    }
                }
                b"FILE" => {}
                _ => bail!("GGPK directory at {offset} lists a record that is not live"),
            }
        }
        Ok(false)
    })();
    ancestors.pop();
    result
}

fn check_traversal_offset(ggpk: &GgpkArchive, offset: u64, ancestors: &[u64]) -> Result<()> {
    if usize::try_from(offset)
        .ok()
        .and_then(|offset| offset.checked_add(8))
        .is_none_or(|end| end > ggpk.mmap.len())
    {
        bail!("GGPK record offset {offset} is outside Content.ggpk");
    }
    if ancestors.contains(&offset) {
        bail!("GGPK record cycle at offset {offset}");
    }
    if ancestors.len() >= 128 {
        bail!("GGPK directory nesting exceeds 128 records");
    }
    Ok(())
}

fn ggpk_find_record(
    ggpk: &GgpkArchive,
    offset: u64,
    base: &str,
    wanted: &str,
    ancestors: &mut Vec<u64>,
) -> Result<Option<GgpkFileSpan>> {
    check_traversal_offset(ggpk, offset, ancestors)?;
    ancestors.push(offset);
    let mut cursor = Cursor::new(ggpk.mmap.as_ref());
    cursor.set_position(offset);

    let record_size = u64::from(cursor.read_u32::<LittleEndian>()?);
    let record_tag = read_ggpk_record_tag(&mut cursor)?;
    let result = (|| match record_tag.as_str() {
        "GGPK" => {
            let _version = cursor.read_u32::<LittleEndian>()?;
            let records = (record_size.saturating_sub(12)) / 8;
            for _ in 0..records {
                let child_offset = cursor.read_u64::<LittleEndian>()?;
                if let Some(span) = ggpk_find_record(ggpk, child_offset, base, wanted, ancestors)? {
                    return Ok(Some(span));
                }
            }
            Ok(None)
        }
        "PDIR" => {
            let _name_length = cursor.read_u32::<LittleEndian>()?;
            let entries_len = cursor.read_u32::<LittleEndian>()?;
            cursor.seek(SeekFrom::Current(32))?;
            let name = read_ggpk_string(&mut cursor, ggpk.use_utf32())?;
            let path = join_ggpk_path(base, &name);
            if !path_could_contain(&path, wanted) {
                return Ok(None);
            }

            let entries = (cursor.position(), entries_len);
            for (_, child_offset) in
                lookup_order(ggpk, entries, offset + record_size, &path, wanted)
            {
                if let Some(span) = ggpk_find_record(ggpk, child_offset, &path, wanted, ancestors)?
                {
                    return Ok(Some(span));
                }
            }
            Ok(None)
        }
        "FILE" => {
            let (filename, span) = read_file_record(ggpk, offset)?;
            Ok((join_ggpk_path(base, &filename) == wanted).then_some(span))
        }
        "FREE" => Ok(None),
        other => bail!("unsupported GGPK record type {other}"),
    })();
    ancestors.pop();
    result
}

fn ggpk_record_name(ggpk: &GgpkArchive, offset: u64) -> Result<String> {
    if usize::try_from(offset)
        .ok()
        .and_then(|offset| offset.checked_add(16))
        .is_none_or(|end| end > ggpk.mmap.len())
    {
        bail!("GGPK record offset {offset} is outside Content.ggpk");
    }
    let mut cursor = Cursor::new(ggpk.mmap.as_ref());
    cursor.set_position(offset);
    let _record_size = cursor.read_u32::<LittleEndian>()?;
    let record_tag = read_ggpk_record_tag(&mut cursor)?;
    match record_tag.as_str() {
        "PDIR" => {
            let _name_length = cursor.read_u32::<LittleEndian>()?;
            let _entries_len = cursor.read_u32::<LittleEndian>()?;
            cursor.seek(SeekFrom::Current(32))?;
            read_ggpk_string(&mut cursor, ggpk.use_utf32())
        }
        "FILE" => {
            let _name_length = cursor.read_u32::<LittleEndian>()?;
            cursor.seek(SeekFrom::Current(32))?;
            read_ggpk_string(&mut cursor, ggpk.use_utf32())
        }
        other => bail!("expected GGPK named record, found {other}"),
    }
}

fn read_ggpk_record_tag(cursor: &mut Cursor<&[u8]>) -> Result<String> {
    let mut bytes = [0u8; 4];
    cursor.read_exact(&mut bytes)?;
    String::from_utf8(bytes.to_vec()).context("GGPK record tag is not UTF-8")
}

fn read_ggpk_string(cursor: &mut Cursor<&[u8]>, utf32: bool) -> Result<String> {
    if utf32 {
        let mut chars = Vec::new();
        loop {
            let value = cursor.read_u32::<LittleEndian>()?;
            if value == 0 {
                break;
            }
            chars.push(char::from_u32(value).ok_or_else(|| {
                anyhow!("GGPK path contains invalid UTF-32 scalar value {value:#x}")
            })?);
        }
        Ok(chars.into_iter().collect())
    } else {
        let mut units = Vec::new();
        loop {
            let value = cursor.read_u16::<LittleEndian>()?;
            if value == 0 {
                break;
            }
            units.push(value);
        }
        String::from_utf16(&units).context("GGPK path is not valid UTF-16")
    }
}

fn join_ggpk_path(base: &str, name: &str) -> String {
    match (base.is_empty(), name.is_empty()) {
        (true, true) => String::new(),
        (true, false) => name.to_string(),
        (false, true) => base.to_string(),
        (false, false) => format!("{base}/{name}"),
    }
}

pub(super) fn ggpk_file_record(name: &str, data: &[u8], utf32: bool) -> Result<Vec<u8>> {
    let name_bytes = ggpk_name_bytes(name, utf32);
    let mut out = Vec::new();
    out.write_u32::<LittleEndian>(u32::try_from(
        4 + 4 + 4 + 32 + name_bytes.len() + data.len(),
    )?)?;
    out.extend_from_slice(b"FILE");
    out.write_u32::<LittleEndian>(ggpk_name_units(name)?)?;
    out.extend_from_slice(&[0; 32]);
    out.extend_from_slice(&name_bytes);
    out.extend_from_slice(data);
    Ok(out)
}

pub(super) fn ggpk_pdir_record(
    name: &str,
    digest: &[u8; 32],
    entries: &[GgpkPdirEntry],
    utf32: bool,
) -> Result<Vec<u8>> {
    let name_bytes = ggpk_name_bytes(name, utf32);
    let mut out = Vec::new();
    out.write_u32::<LittleEndian>(u32::try_from(
        4 + 4 + 4 + 4 + 32 + name_bytes.len() + entries.len() * 12,
    )?)?;
    out.extend_from_slice(b"PDIR");
    out.write_u32::<LittleEndian>(ggpk_name_units(name)?)?;
    out.write_u32::<LittleEndian>(u32::try_from(entries.len())?)?;
    out.extend_from_slice(digest);
    out.extend_from_slice(&name_bytes);
    for entry in entries {
        out.write_u32::<LittleEndian>(entry.name_hash)?;
        out.write_u64::<LittleEndian>(entry.offset)?;
    }
    Ok(out)
}

fn ggpk_name_units(name: &str) -> Result<u32> {
    Ok(u32::try_from(name.chars().count() + 1)?)
}

fn ggpk_name_bytes(name: &str, utf32: bool) -> Vec<u8> {
    if utf32 {
        name.chars()
            .map(|ch| ch as u32)
            .chain(std::iter::once(0))
            .flat_map(u32::to_le_bytes)
            .collect()
    } else {
        name.encode_utf16()
            .chain(std::iter::once(0))
            .flat_map(u16::to_le_bytes)
            .collect()
    }
}

pub(super) fn ggpk_name_hash(name: &str) -> u32 {
    let lower = name.to_lowercase();
    let bytes = lower
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<_>>();
    murmur2_32(&bytes)
}

fn path_could_contain(path: &str, wanted: &str) -> bool {
    path.is_empty() || wanted == path || wanted.starts_with(&format!("{path}/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(children: &[u64]) -> Vec<u8> {
        let mut bytes = ((12 + children.len() * 8) as u32).to_le_bytes().to_vec();
        bytes.extend_from_slice(b"GGPK");
        bytes.extend_from_slice(&3u32.to_le_bytes());
        for offset in children {
            bytes.extend_from_slice(&offset.to_le_bytes());
        }
        bytes
    }

    fn assert_bad_traversal(bytes: &[u8], expected: &str) {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("Content.ggpk");
        fs::write(&path, bytes).unwrap();
        let archive = GgpkArchive::from_file(&path).unwrap();
        assert!(
            ggpk_find_file(&archive, "Bundles2/_.index.bin")
                .unwrap_err()
                .to_string()
                .contains(expected)
        );
        assert!(
            ggpk_find_pdir(&archive, "Bundles2")
                .unwrap_err()
                .to_string()
                .contains(expected)
        );
    }

    #[test]
    fn cyclic_archive_returns_an_error_in_both_walkers() {
        assert_bad_traversal(&root(&[0]), "cycle");
        let mut indirect = root(&[20]);
        indirect.extend_from_slice(&root(&[0]));
        assert_bad_traversal(&indirect, "cycle");
    }

    #[test]
    fn excessively_deep_archive_returns_an_error_in_both_walkers() {
        let mut bytes = Vec::new();
        for depth in 0..130 {
            bytes.extend_from_slice(&root(&[(depth + 1) * 20]));
        }
        bytes.extend_from_slice(&8u32.to_le_bytes());
        bytes.extend_from_slice(b"FREE");
        assert_bad_traversal(&bytes, "nesting exceeds");
    }

    #[test]
    fn overflowing_record_offset_returns_an_error_in_both_walkers() {
        assert_bad_traversal(&root(&[u64::MAX]), "outside");
    }

    fn free(size: u32) -> Vec<u8> {
        let mut bytes = size.to_le_bytes().to_vec();
        bytes.extend_from_slice(b"FREE");
        bytes.extend_from_slice(&0u64.to_le_bytes());
        bytes
    }

    fn file(name: &str, digest: u8, data: &[u8]) -> Vec<u8> {
        let mut bytes = ggpk_file_record(name, data, false).unwrap();
        bytes[12..44].fill(digest);
        bytes
    }

    /// Returns the bytes and each record's offset.
    fn build(
        records: &[Vec<u8>],
        referenced: &[usize],
        free_head: Option<usize>,
    ) -> (Vec<u8>, Vec<u64>) {
        let entry = |offset| GgpkPdirEntry {
            name: String::new(),
            name_hash: 0,
            offset,
        };
        let root_size = ggpk_pdir_record("", &[0; 32], &[entry(0)], false)
            .unwrap()
            .len() as u64;
        let bundles2_size = ggpk_pdir_record(
            "Bundles2",
            &[0; 32],
            &vec![entry(0); referenced.len()],
            false,
        )
        .unwrap()
        .len() as u64;
        let mut next = 28 + root_size + bundles2_size;
        let offsets = records
            .iter()
            .map(|record| {
                next += record.len() as u64;
                next - record.len() as u64
            })
            .collect::<Vec<_>>();
        let entries = referenced
            .iter()
            .map(|&i| entry(offsets[i]))
            .collect::<Vec<_>>();
        let mut bytes = root(&[28, free_head.map_or(0, |i| offsets[i])]);
        bytes.extend(ggpk_pdir_record("", &[0; 32], &[entry(28 + root_size)], false).unwrap());
        bytes.extend(ggpk_pdir_record("Bundles2", &[0; 32], &entries, false).unwrap());
        bytes.extend(records.concat());
        (bytes, offsets)
    }

    fn flat_meta(appended_start: u64) -> GgpkBackupMeta {
        GgpkBackupMeta {
            bundles2_offset_pos: 0,
            original_bundles2_offset: 0,
            appended_start,
            appended_end: u64::MAX,
            folders: None,
        }
    }

    fn tail_in_use(bytes: &[u8], tail_start: u64) -> bool {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("Content.ggpk");
        fs::write(&path, bytes).unwrap();
        ggpk_tail_in_use(
            &GgpkArchive::from_file(&path).unwrap(),
            &flat_meta(tail_start),
        )
    }

    #[test]
    fn a_free_record_in_the_tail_counts_as_in_use() {
        let (bytes, offsets) = build(&[free(16)], &[], Some(0));
        assert!(tail_in_use(&bytes, offsets[0]));
        assert!(!tail_in_use(&bytes, bytes.len() as u64));

        let index = file("_.index.bin", 0, &free(16));
        let (mut bytes, offsets) = build(&[free(16), index], &[], Some(0));
        let len = bytes.len() as u64;
        assert!(!tail_in_use(&bytes, offsets[1]));
        let link = offsets[0] as usize + 8;
        bytes[link..link + 8].copy_from_slice(&(len - 16).to_le_bytes());
        assert!(tail_in_use(&bytes, offsets[1]));
    }

    #[test]
    fn a_live_record_that_crosses_the_cut_counts_as_in_use() {
        let index = file("_.index.bin", 0, &[0; 32]);
        for (referenced, in_use) in [(&[][..], false), (&[0][..], true)] {
            let (bytes, _) = build(std::slice::from_ref(&index), referenced, None);
            assert_eq!(tail_in_use(&bytes, bytes.len() as u64 - 16), in_use);
        }
    }

    #[test]
    fn a_second_header_directory_counts_as_in_use() {
        let extra = |offset| {
            let entry = GgpkPdirEntry {
                name: String::new(),
                name_hash: 0,
                offset,
            };
            ggpk_pdir_record("Extra", &[0; 32], &[entry], false).unwrap()
        };
        let index = file("_.index.bin", 0, b"index");
        let (_, offsets) = build(&[extra(0), index.clone()], &[], None);
        let (mut bytes, _) = build(&[extra(offsets[1]), index], &[], None);
        assert!(!tail_in_use(&bytes, offsets[1]));
        bytes[20..28].copy_from_slice(&offsets[0].to_le_bytes());
        assert!(tail_in_use(&bytes, offsets[1]));
    }

    #[test]
    fn both_walkers_pick_the_same_duplicate_directory() {
        let entry = |name_hash, offset| GgpkPdirEntry {
            name: String::new(),
            name_hash,
            offset,
        };
        let dir = |file| ggpk_pdir_record("Bundles2", &[0; 32], &[entry(0, file)], false).unwrap();
        let root_size = ggpk_pdir_record("", &[0; 32], &[entry(0, 0), entry(0, 0)], false)
            .unwrap()
            .len() as u64;
        let first = 28 + root_size;
        let second = first + dir(0).len() as u64;
        let first_file = second + dir(0).len() as u64;
        let index = |data: &[u8]| ggpk_file_record("_.index.bin", data, false).unwrap();
        let second_file = first_file + index(b"aaaa").len() as u64;
        let root_entries = [entry(0, first), entry(ggpk_name_hash("Bundles2"), second)];
        let mut bytes = root(&[28, 28]);
        bytes.extend(ggpk_pdir_record("", &[0; 32], &root_entries, false).unwrap());
        bytes.extend(dir(first_file));
        bytes.extend(dir(second_file));
        bytes.extend(index(b"aaaa"));
        bytes.extend(index(b"bbbb"));
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("Content.ggpk");
        fs::write(&path, bytes).unwrap();
        let archive = GgpkArchive::from_file(&path).unwrap();

        let span = ggpk_find_file(&archive, "Bundles2/_.index.bin")
            .unwrap()
            .unwrap();
        assert_eq!(&archive.mmap[span.begin..span.begin + span.len], b"bbbb");
        let pdir = ggpk_find_pdir(&archive, "Bundles2").unwrap().unwrap();
        assert_eq!(pdir.offset, second);
    }

    #[test]
    fn a_bad_entry_count_does_not_hide_the_index() {
        let index = file("_.index.bin", 0, b"index");
        let (mut bytes, _) = build(&[index], &[0], None);
        bytes[28 + 12..28 + 16].copy_from_slice(&0x0100_0000u32.to_le_bytes());
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("Content.ggpk");
        fs::write(&path, bytes).unwrap();
        let archive = GgpkArchive::from_file(&path).unwrap();

        assert!(
            ggpk_find_file(&archive, "Bundles2/_.index.bin")
                .unwrap()
                .is_some()
        );
        assert!(ggpk_find_pdir(&archive, "Bundles2").unwrap().is_some());
        assert!(ggpk_pdir_at(&archive, 28).is_err());
        assert!(ggpk_tail_in_use(
            &archive,
            &flat_meta(archive.mmap.len() as u64 - 8)
        ));
    }

    #[test]
    fn every_bundles2_in_the_root_is_checked() {
        let entry = |offset| GgpkPdirEntry {
            name: String::new(),
            name_hash: 0,
            offset,
        };
        let root_size = ggpk_pdir_record("", &[0; 32], &[entry(0), entry(0)], false)
            .unwrap()
            .len() as u64;
        let empty = ggpk_pdir_record("Bundles2", &[0; 32], &[], false).unwrap();
        let first = 28 + root_size;
        let second = first + empty.len() as u64;
        let index_at = second
            + ggpk_pdir_record("Bundles2", &[0; 32], &[entry(0)], false)
                .unwrap()
                .len() as u64;
        let mut bytes = root(&[28, 0]);
        bytes
            .extend(ggpk_pdir_record("", &[0; 32], &[entry(first), entry(second)], false).unwrap());
        bytes.extend(empty);
        bytes.extend(ggpk_pdir_record("Bundles2", &[0; 32], &[entry(index_at)], false).unwrap());
        bytes.extend(file("_.index.bin", 0, b"index"));

        assert!(tail_in_use(&bytes, index_at));
    }

    #[test]
    fn generated_bundle_names_ignore_case() {
        assert!(is_generated_bundle("TinyPoe2Smoother_0.bundle.bin"));
        assert!(is_generated_bundle("TINYPOE2SMOOTHER_3.BUNDLE.BIN"));
        assert!(!is_generated_bundle("TinyPoe2Smoother_0.bundle"));
        assert!(!is_generated_bundle("LibGGPK3_0.bundle.bin"));
        assert!(!is_generated_bundle("\u{e9}".repeat(20).as_str()));
    }

    #[test]
    fn only_our_records_may_sit_in_the_tail() {
        for (digest, in_use) in [(0, false), (7, true)] {
            let (bytes, offsets) = build(&[file("_.index.bin", digest, b"index")], &[], None);
            assert_eq!(tail_in_use(&bytes, offsets[0]), in_use);
        }
        let (bytes, offsets) = build(&[file("_.index.bin", 0, b"index"), vec![1; 4]], &[], None);
        assert!(!tail_in_use(&bytes, offsets[0]));
        assert!(tail_in_use(&bytes, offsets[1]));
    }

    #[test]
    fn records_inside_free_space_count_as_freed() {
        let orphan = ggpk_pdir_record("Bundles2", &[0; 32], &[], false).unwrap();
        let (bytes, offsets) = build(&[free(16 + orphan.len() as u32), orphan], &[], Some(0));
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("Content.ggpk");
        fs::write(&path, bytes).unwrap();
        let archive = GgpkArchive::from_file(&path).unwrap();
        let live = ggpk_find_pdir(&archive, "Bundles2").unwrap().unwrap();

        assert!(ggpk_records_freed(&archive, &[offsets[1]]));
        assert!(!ggpk_records_freed(&archive, &[live.offset]));
    }

    #[test]
    fn repeated_sibling_offsets_are_not_cycles() {
        for record in [
            ggpk_pdir_record("Other", &[0; 32], &[], false).unwrap(),
            ggpk_file_record("other.bin", b"data", false).unwrap(),
        ] {
            let temp = tempfile::tempdir().unwrap();
            let path = temp.path().join("Content.ggpk");
            let mut bytes = root(&[28, 28]);
            bytes.extend_from_slice(&record);
            fs::write(&path, bytes).unwrap();
            let archive = GgpkArchive::from_file(&path).unwrap();
            assert!(
                ggpk_find_file(&archive, "Bundles2/_.index.bin")
                    .unwrap()
                    .is_none()
            );
            assert!(ggpk_find_pdir(&archive, "Bundles2").unwrap().is_none());
        }
    }
}
