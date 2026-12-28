use crate::backup::{BackupEntry, BackupStore, ggpk_backup_meta};
use crate::bundle::{BundleIndex, BundleStore, apply_bundle_replacements, decompress_bundle};
use crate::install::{
    InstallLayout, detect_install_layout, display_path, ensure_game_not_running,
    normalized_game_dir, resolve_game_dir,
};
use crate::patches::{
    ACTIONTYPES_DATC64_PATH, ACTIVESKILLS_DATC64_PATH, AtlasNode, EffectSkillCatalogEntry,
    ITEM_VISUAL_EFFECT_DATC64_PATH, MonsterEffectCatalogEntry, MtxCatalogEntry,
    OtherEffectCatalogEntry, PatchChange, PatchId, PatchParams, StatCatalogEntry,
    build_effect_skill_catalog, build_monster_effect_catalog, build_mtx_catalog,
    build_other_effect_catalog, compute_patch_set, load_atlas_nodes, parse_stat_catalog,
};
use anyhow::{Context, Result, anyhow, bail};
use rayon::prelude::*;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[cfg(not(target_os = "macos"))]
const GGPK_REPAIR: &str = "Run PackCheck.exe in the game folder. Then start the launcher and let it finish. \
     Close the launcher and the game, then reopen this app.";
#[cfg(target_os = "macos")]
const GGPK_REPAIR: &str = "Run PackCheck from the native app's Contents/MacOS folder with the game and launcher closed (or use PackCheck.exe for a Wine installation). Then let the official launcher finish repairing the files and close it before reopening this app.";
const PATCH_REMOVED: &str = "The old patch was removed before this error";
const GEARS_VIDEO_MISSING: &str = "The loading video for Gears was not found.";
const GEARS_STILL_SHOW: &str =
    "The gears could not be hidden. Close the game and click Apply again.";

/// The launcher alone can't repair Content.ggpk. PackCheck must run first.
fn repair_hint(layout: InstallLayout) -> &'static str {
    match layout {
        InstallLayout::LooseBundles => "Verify the game files in Steam",
        InstallLayout::ContentGgpk => {
            #[cfg(target_os = "macos")]
            {
                "Run the game's PackCheck tool and let the official launcher finish"
            }
            #[cfg(not(target_os = "macos"))]
            {
                "Run PackCheck.exe in the game folder, then start the launcher and let it finish"
            }
        }
    }
}

/// Status doesn't reload on its own, and Apply is blocked while the game runs.
pub fn repair_steps(layout: InstallLayout) -> &'static str {
    match layout {
        InstallLayout::LooseBundles => "Verify the game files in Steam. Then reopen this app.",
        InstallLayout::ContentGgpk => GGPK_REPAIR,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatchState {
    Clean,
    Patched,
    /// Standalone only. The index lists our bundle, but the launcher deleted it.
    PatchDamaged,
    StaleBackup,
    PatchedMissingBackup,
    OtherInstallBackup,
    /// Not patched, and the folder that owns the backup is not an install right now.
    MissingInstallBackup,
    ForeignEdit,
}

impl PatchState {
    /// Restoring a stale backup cleans up after a failed Apply or Restore.
    pub fn can_restore(self) -> bool {
        matches!(
            self,
            Self::Patched | Self::PatchDamaged | Self::StaleBackup | Self::MissingInstallBackup
        )
    }

    pub fn has_stale_backup(self) -> bool {
        matches!(self, Self::StaleBackup | Self::MissingInstallBackup)
    }
}

#[derive(Debug, Clone)]
pub struct AppStatus {
    pub game_dir: PathBuf,
    pub index_path: PathBuf,
    pub index_display_path: String,
    pub install_layout: InstallLayout,
    pub indexed_paths: usize,
    pub backup_path: PathBuf,
    pub has_backup: bool,
    pub patch_state: PatchState,
    pub backup_owner: Option<PathBuf>,
    pub mtx_catalog: Vec<MtxCatalogEntry>,
    pub atlas_nodes: Result<Vec<AtlasNode>, String>,
}

#[derive(Debug, Clone)]
pub struct PatchRequest {
    pub game_dir: Option<PathBuf>,
    pub patches: Vec<PatchId>,
    pub params: PatchParams,
    /// The missing game folder whose backup the user agreed to delete.
    pub forget_backup_of: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct PatchPreview {
    pub game_dir: PathBuf,
    pub patches: Vec<PatchId>,
    pub changes: Vec<PatchChange>,
}

#[derive(Debug, Clone)]
pub struct ApplyReport {
    pub game_dir: PathBuf,
    pub changed_files: usize,
    pub touched_paths: Vec<PathBuf>,
    pub backup_path: PathBuf,
    pub gears_note: Option<&'static str>,
}

#[derive(Debug, Clone)]
pub struct RestoreReport {
    pub game_dir: PathBuf,
    pub restored_files: usize,
    pub backup_removed: bool,
}

#[derive(Debug, Clone)]
pub struct PathSearchResult {
    pub path: String,
    pub has_record: bool,
}

#[derive(Debug, Clone)]
pub struct InspectedPath {
    pub path: String,
    pub size: usize,
    pub bytes: Vec<u8>,
    pub text_preview: Option<String>,
}

pub fn load_status(game_dir: Option<PathBuf>) -> Result<AppStatus> {
    load_status_with_store(game_dir, &BackupStore::from_default_location()?, None)
}

fn load_status_with_store(
    game_dir: Option<PathBuf>,
    backup: &BackupStore,
    cache_dir: Option<PathBuf>,
) -> Result<AppStatus> {
    crate::timing!("load_status_total");
    let game_dir = resolve_game_dir(game_dir)?;
    let mut store = match cache_dir {
        Some(cache_dir) => BundleStore::new_with_cache_dir(game_dir.clone(), cache_dir),
        None => BundleStore::new(&game_dir),
    };
    let index = store.open_shared_index()?;
    let indexed_paths = index.paths().len();
    let has_backup = backup.has_backup();
    let (patch_state, backup_owner) = install_patch_state(
        backup,
        &game_dir,
        index_is_patched(&index),
        index_has_foreign_bundle(&index),
        || generated_bundle_missing(&store, &index),
    );
    let index_display_path = store.index_display_path();
    let mtx_catalog = build_mtx_catalog(index.paths());
    let atlas_nodes = load_atlas_nodes(&store, &index).map_err(|err| format!("{err:#}"));

    Ok(AppStatus {
        game_dir,
        index_path: store.index_path,
        index_display_path,
        install_layout: store.layout,
        indexed_paths,
        backup_path: backup.path().to_path_buf(),
        has_backup,
        patch_state,
        backup_owner,
        mtx_catalog,
        atlas_nodes,
    })
}

pub fn preview_patches(request: PatchRequest) -> Result<PatchPreview> {
    crate::timing!("preview_patches_total");
    let game_dir = resolve_game_dir(request.game_dir)?;
    let mut store = BundleStore::new(&game_dir);
    let index = store.open_shared_index()?;
    let patch_set = compute_patch_set(&store, &index, &request.patches, &request.params)?;

    Ok(PatchPreview {
        game_dir,
        patches: request.patches,
        changes: patch_set.changes,
    })
}

pub fn apply_patches(request: PatchRequest) -> Result<ApplyReport> {
    apply_patches_with_store(request, &BackupStore::from_default_location()?)
}

fn apply_patches_with_store(request: PatchRequest, backup: &BackupStore) -> Result<ApplyReport> {
    crate::timing!("apply_patches_total");
    let _lock = backup.lock()?;
    apply_under_lock(request, backup, false)
}

fn apply_under_lock(
    request: PatchRequest,
    backup: &BackupStore,
    replacing: bool,
) -> Result<ApplyReport> {
    let game_dir = resolve_game_dir(request.game_dir)?;
    ensure_game_not_running(&game_dir)?;
    let mut store = BundleStore::new(&game_dir);

    if !store.index_exists()? {
        bail!(
            "index file not found at {}.\nVerify game install or choose the game folder with Browse",
            store.index_display_path()
        );
    }

    let steam_index = steam_index_identity(&store)?;
    let mut index = match store.open_index() {
        Ok(idx) => idx,
        Err(e) => bail!(
            "failed to read/decode {}.\n  Cause: {}\n{}",
            store.index_display_path(),
            e,
            repair_hint(store.layout)
        ),
    };
    let patch_state = classify_patch_state(
        backup.has_backup(),
        index_is_patched(&index),
        index_has_foreign_bundle(&index),
    );
    let ensure_owner = || {
        ensure_backup_is_for(
            backup,
            &game_dir,
            patch_state.has_stale_backup(),
            request.forget_backup_of.as_deref(),
        )
    };
    ensure_owner()?;
    if patch_state == PatchState::Patched && !replacing {
        // Windows can't shrink Content.ggpk while this store maps it.
        drop(index);
        drop(store);
        let restored = restore_under_lock(game_dir, backup, request.forget_backup_of.as_deref())?;
        let request = PatchRequest {
            game_dir: Some(restored.game_dir),
            ..request
        };
        return apply_under_lock(request, backup, true)
            .map_err(|err| anyhow!("{PATCH_REMOVED}.\n  Cause: {err:#}"));
    }
    ensure_can_apply(patch_state, backup.path(), store.layout)?;
    if patch_state.has_stale_backup()
        && matches!(store.layout, InstallLayout::ContentGgpk)
        && let Ok(entries) = backup.entries()
    {
        recheck_before_write(&store, steam_index)?;
        if trim_stale_ggpk_tail(&mut store, &entries)? {
            store = BundleStore::new(&game_dir);
            index = store.open_index()?;
        }
    }

    let patch_set = compute_patch_set(&store, &index, &request.patches, &request.params)?;

    if patch_set.changes.is_empty() {
        if replacing {
            bail!("selected patches produced no changes.\nThis game version may be unsupported");
        }
        bail!(
            "selected patches produced no changes.\n\
             The game may already be patched or this game version may be unsupported"
        );
    }

    for change in &patch_set.changes {
        if !store.bundle_exists(&change.bundle_name)? {
            bail!(
                "bundle file required by '{}' not found: {}.\n{}",
                change.path,
                store.bundle_display_path(&change.bundle_name),
                repair_hint(store.layout)
            );
        }
    }

    // The game may have started while the patch set was built.
    ensure_game_not_running(&game_dir)?;

    let original_index = match store.layout {
        InstallLayout::LooseBundles => Some(store.read_index_bytes()?),
        InstallLayout::ContentGgpk => None,
    };
    #[cfg(test)]
    if let Some(hook) = BEFORE_STEAM_RECHECK.take() {
        hook(&game_dir);
    }
    // A Steam update or another tool may have rewritten the index while the patch was built.
    if steam_index_identity(&store)? != steam_index {
        bail!(
            "{} changed while preparing patch.\n  Wait for Steam to finish updating, then retry",
            store.index_display_path()
        );
    }

    // The drive of a missing install may be back by now.
    ensure_owner()?;
    show_loading_video(&store)?;

    if patch_state.has_stale_backup() {
        backup.remove().with_context(|| {
            format!(
                "failed to remove obsolete backup at {}",
                backup.path().display()
            )
        })?;
    }

    if let Some(original_index) = original_index {
        let rel_paths = vec![(PathBuf::from("Bundles2/_.index.bin"), original_index)];

        backup
            .ensure_original_bytes(&game_dir, &rel_paths)
            .inspect_err(|_| {
                let _ = backup.remove();
            })
            .with_context(|| {
                format!(
                    "failed to create backup at {}.\n  Check disk space and permissions",
                    backup.path().display()
                )
            })?;
    }

    let write_target = match store.layout {
        InstallLayout::ContentGgpk => store.index_display_path(),
        InstallLayout::LooseBundles => store
            .bundles_dir
            .join("TinyPoe2Smoother")
            .display()
            .to_string(),
    };
    let write_report = apply_bundle_replacements(
        &mut store,
        &mut index,
        &patch_set.replacements,
        Some(backup),
        |store| recheck_before_write(store, steam_index),
    )
    .map_err(|err| {
        let hint = if backup.has_backup() {
            "\n  Restore to clean up"
        } else if replacing {
            // The caller adds that the old patch was removed.
            ""
        } else {
            "\n  Nothing was changed"
        };
        anyhow!("failed to write generated bundle to {write_target}.\n  Cause: {err:#}{hint}")
    })?;

    let hide_gears = request.patches.contains(&PatchId::LoadingScreen)
        && request
            .params
            .options
            .enabled(PatchId::LoadingScreen, "gears");
    let gears_note = if hide_gears {
        hide_loading_video(&store).err().map(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                GEARS_VIDEO_MISSING
            } else {
                GEARS_STILL_SHOW
            }
        })
    } else {
        None
    };

    Ok(ApplyReport {
        game_dir,
        changed_files: patch_set.changes.len(),
        touched_paths: write_report.touched_paths,
        backup_path: backup.path().to_path_buf(),
        gears_note,
    })
}

/// `forget_backup_of` works as in `PatchRequest`.
pub fn restore_backup(
    game_dir: Option<PathBuf>,
    forget_backup_of: Option<&Path>,
) -> Result<RestoreReport> {
    let game_dir = resolve_game_dir(game_dir)?;
    let backup = BackupStore::from_default_location()?;
    restore_with_consent(game_dir, &backup, forget_backup_of)
}

fn restore_with_consent(
    game_dir: PathBuf,
    backup: &BackupStore,
    forget_backup_of: Option<&Path>,
) -> Result<RestoreReport> {
    let _lock = backup.lock()?;
    restore_under_lock(game_dir, backup, forget_backup_of)
}

fn restore_under_lock(
    game_dir: PathBuf,
    backup: &BackupStore,
    forget_backup_of: Option<&Path>,
) -> Result<RestoreReport> {
    ensure_game_not_running(&game_dir)?;
    ensure_backup_is_for(backup, &game_dir, false, None)?;
    let restored_files = if backup.has_backup() {
        let entries = backup
            .entries()
            .with_context(|| format!("failed to read backup {}", backup.path().display()));
        let mut store = BundleStore::new(&game_dir);
        let steam_index = steam_index_identity(&store)?;
        let (patched, foreign) = {
            let index = store.open_index().with_context(|| {
                format!(
                    "failed to read current index before restore: {}",
                    store.index_display_path()
                )
            })?;
            (index_is_patched(&index), index_has_foreign_bundle(&index))
        };
        if foreign {
            bail!(
                "another tool changed the game files.\n{}",
                repair_steps(store.layout)
            );
        }
        ensure_backup_is_for(backup, &game_dir, !patched, forget_backup_of)?;
        if !patched {
            recheck_before_write(&store, steam_index)?;
            let entries = entries?;
            show_loading_video(&store)?;
            trim_stale_ggpk_tail(&mut store, &entries)?;
            crate::backup::remove_generated_bundles(&game_dir)?;
            backup.remove().with_context(|| {
                format!(
                    "failed to remove obsolete backup at {}",
                    backup.path().display()
                )
            })?;
            store.clear_cache();
            return Ok(RestoreReport {
                game_dir,
                restored_files: 0,
                backup_removed: true,
            });
        }
        let entries =
            entries.map_err(|err| anyhow!("{err:#}.\n  {}", repair_steps(store.layout)))?;
        if entries.is_empty() {
            bail!(
                "backup exists but is empty at {}.\n  {}",
                backup.path().display(),
                repair_steps(store.layout)
            );
        }
        let overlay_restore = matches!(
            detect_install_layout(&game_dir)?,
            InstallLayout::ContentGgpk
        );
        let restored_ggpk_index = if overlay_restore {
            let meta = ggpk_backup_meta(&entries)?.ok_or_else(|| {
                anyhow!(
                    "the backup at {} has no Content.ggpk data, so it can't restore this install.\n  {GGPK_REPAIR}",
                    backup.path().display()
                )
            })?;
            let (original_is_patched, live_bundles2_offset) = {
                let target = store.ggpk_restore_target(meta).map_err(|err| {
                    anyhow!(
                        "Content.ggpk changed after Apply, so Restore can't undo the patch safely.\n  Cause: {err:#}\n  {GGPK_REPAIR}"
                    )
                })?;
                let original = &target.original_index;
                (
                    index_is_patched(original) || index_has_foreign_bundle(original),
                    target.live_bundles2_offset,
                )
            };
            if original_is_patched {
                bail!("the backup points at an index that is already patched.\n  {GGPK_REPAIR}");
            }
            recheck_before_write(&store, steam_index)?;
            show_loading_video(&store)?;
            let index_display_path = store.index_display_path();
            store
                .restore_ggpk_backup(meta, live_bundles2_offset)
                .map_err(|err| {
                    anyhow!("failed to restore {index_display_path}.\n  Cause: {err:#}")
                })?;
            store.remove_legacy_overlay_files()?;
            1
        } else {
            let original = entries
                .iter()
                .find(|entry| entry.rel_path == Path::new("Bundles2/_.index.bin"))
                .context("it has no game index")
                .and_then(|entry| BundleIndex::parse(decompress_bundle(&entry.bytes)?))
                .map_err(|err| {
                    anyhow!(
                        "the backup at {} is damaged, so it can't restore this install.\n  Cause: {err:#}\n  {}",
                        backup.path().display(),
                        repair_steps(InstallLayout::LooseBundles)
                    )
                })?;
            if index_is_patched(&original) || index_has_foreign_bundle(&original) {
                bail!(
                    "the backup holds an index that is already patched.\n  {}",
                    repair_steps(InstallLayout::LooseBundles)
                );
            }
            recheck_before_write(&store, steam_index)?;
            show_loading_video(&store)?;
            0
        };
        restored_ggpk_index
            + backup
                .restore(&entries, &game_dir, overlay_restore)
                .with_context(|| format!("restore from {} failed", backup.path().display()))?
    } else {
        eprintln!("No backup found at {}", backup.path().display());
        0
    };
    let store = BundleStore::new(&game_dir);
    store.clear_cache();
    Ok(RestoreReport {
        game_dir,
        restored_files,
        backup_removed: restored_files > 0,
    })
}

#[cfg(test)]
thread_local! {
    static BEFORE_STEAM_RECHECK: std::cell::Cell<Option<fn(&Path)>> =
        const { std::cell::Cell::new(None) };
}

fn steam_index_identity(store: &BundleStore) -> Result<Option<(u64, std::time::SystemTime)>> {
    if store.layout != InstallLayout::LooseBundles {
        return Ok(None);
    }
    let meta = std::fs::metadata(&store.index_path)
        .with_context(|| format!("failed to read {}", store.index_display_path()))?;
    Ok(Some((meta.len(), meta.modified()?)))
}

/// The game or a Steam update may have started while we prepared the write.
fn recheck_before_write(
    store: &BundleStore,
    steam_index: Option<(u64, std::time::SystemTime)>,
) -> Result<()> {
    #[cfg(test)]
    if let Some(hook) = BEFORE_STEAM_RECHECK.take() {
        hook(&store.game_dir);
    }
    ensure_game_not_running(&store.game_dir)?;
    if steam_index_identity(store)? != steam_index {
        bail!(
            "Steam or another tool updated {}.\n  Wait for Steam to finish updating, then retry",
            store.index_display_path()
        );
    }
    Ok(())
}

fn show_loading_video(store: &BundleStore) -> Result<()> {
    match store.layout {
        InstallLayout::LooseBundles => crate::backup::show_loading_video(&store.game_dir),
        InstallLayout::ContentGgpk => store.show_ggpk_loading_video(),
    }
}

fn hide_loading_video(store: &BundleStore) -> std::io::Result<()> {
    match store.layout {
        InstallLayout::LooseBundles => crate::backup::hide_loading_video(&store.game_dir),
        InstallLayout::ContentGgpk => store.hide_ggpk_loading_video(),
    }
}

#[derive(Debug, PartialEq, Eq)]
enum BackupOwner {
    ThisInstall,
    OtherInstall(PathBuf),
    /// On an unplugged drive, moved or deleted.
    MissingInstall(PathBuf),
    Unknown,
}

/// The single backup file stays with the install that wrote it.
fn backup_owner(recorded: Option<&Path>, game_dir: &Path) -> BackupOwner {
    let Some(recorded) = recorded else {
        return BackupOwner::Unknown;
    };
    if detect_install_layout(recorded).is_err() {
        return BackupOwner::MissingInstall(recorded.to_path_buf());
    }
    if normalized_game_dir(recorded) == normalized_game_dir(game_dir) {
        BackupOwner::ThisInstall
    } else {
        BackupOwner::OtherInstall(recorded.to_path_buf())
    }
}

/// Order: OtherInstallBackup, ForeignEdit, PatchDamaged, then the rest.
fn install_patch_state(
    backup: &BackupStore,
    game_dir: &Path,
    index_is_patched: bool,
    index_has_foreign_bundle: bool,
    generated_bundle_missing: impl FnOnce() -> bool,
) -> (PatchState, Option<PathBuf>) {
    let has_backup = backup.has_backup();
    let mut missing_install = None;
    if has_backup {
        let recorded = backup.recorded_game_dir().ok().flatten();
        match backup_owner(recorded.as_deref(), game_dir) {
            BackupOwner::OtherInstall(owner) => {
                return (PatchState::OtherInstallBackup, Some(owner));
            }
            BackupOwner::MissingInstall(owner) => missing_install = Some(owner),
            BackupOwner::ThisInstall | BackupOwner::Unknown => {}
        }
    }
    match classify_patch_state(has_backup, index_is_patched, index_has_foreign_bundle) {
        PatchState::Patched if generated_bundle_missing() => (PatchState::PatchDamaged, None),
        PatchState::StaleBackup if missing_install.is_some() => {
            (PatchState::MissingInstallBackup, missing_install)
        }
        state => (state, None),
    }
}

/// The launcher deletes our bundle when a game update changes Bundles2/Folders.
fn generated_bundle_missing(store: &BundleStore, index: &BundleIndex) -> bool {
    store.layout == InstallLayout::ContentGgpk
        && index
            .bundle_names()
            .filter(|name| {
                name.starts_with("TinyPoe2Smoother_")
                    || name.starts_with("Folders/TinyPoe2Smoother_")
            })
            .any(|name| !matches!(store.bundle_exists(name), Ok(true)))
}

/// `drops_backup` is false for a patched index, because a moved game folder still needs its backup.
fn ensure_backup_is_for(
    backup: &BackupStore,
    game_dir: &Path,
    drops_backup: bool,
    forget_backup_of: Option<&Path>,
) -> Result<()> {
    if !backup.has_backup() {
        return Ok(());
    }
    // A damaged header must not block replacing the backup.
    let recorded = backup.recorded_game_dir().ok().flatten();
    match backup_owner(recorded.as_deref(), game_dir) {
        BackupOwner::OtherInstall(other) => bail!(
            "the backup at {} belongs to another install: {}.\n\
             Select that install and Restore it first",
            backup.path().display(),
            display_path(&other)
        ),
        BackupOwner::MissingInstall(missing)
            if drops_backup && forget_backup_of != Some(missing.as_path()) =>
        {
            bail!(
                "the backup at {} belongs to a game folder that is missing right now: {}.\n\
                 If it is on a drive, connect the drive. Or try again and agree to delete the backup",
                backup.path().display(),
                display_path(&missing)
            )
        }
        BackupOwner::MissingInstall(_) if drops_backup => Ok(()),
        // The dialog asked about another backup, or about a game that was not patched.
        _ if forget_backup_of.is_some() => {
            bail!(
                "the game or its backup changed in the meantime.\n  Nothing was deleted. Try again"
            )
        }
        _ => Ok(()),
    }
}

/// Finishes a Restore that could not shrink Content.ggpk.
fn trim_stale_ggpk_tail(store: &mut BundleStore, entries: &[BackupEntry]) -> Result<bool> {
    if !matches!(store.layout, InstallLayout::ContentGgpk) {
        return Ok(false);
    }
    let Some(meta) = ggpk_backup_meta(entries)? else {
        return Ok(false);
    };
    store.trim_restored_ggpk_tail(meta)
}

fn classify_patch_state(
    has_backup: bool,
    index_is_patched: bool,
    index_has_foreign_bundle: bool,
) -> PatchState {
    match (has_backup, index_is_patched, index_has_foreign_bundle) {
        (_, _, true) => PatchState::ForeignEdit,
        (false, false, false) => PatchState::Clean,
        (true, true, false) => PatchState::Patched,
        (true, false, false) => PatchState::StaleBackup,
        (false, true, false) => PatchState::PatchedMissingBackup,
    }
}

fn index_is_patched(index: &BundleIndex) -> bool {
    index.has_bundle_prefix("TinyPoe2Smoother/")
        || index.has_bundle_prefix("TinyPoe2Smoother_")
        || index.has_bundle_prefix("Folders/TinyPoe2Smoother_")
}

// Our 0.1 builds also wrote LibGGPK3/, but other tools do too, so it can't count as ours.
fn index_has_foreign_bundle(index: &BundleIndex) -> bool {
    index.has_bundle_prefix("LibGGPK3/") || index.has_bundle_prefix("Folders/PoeRedux_")
}

fn ensure_can_apply(
    patch_state: PatchState,
    backup_path: &Path,
    layout: InstallLayout,
) -> Result<()> {
    match patch_state {
        PatchState::Clean | PatchState::StaleBackup | PatchState::MissingInstallBackup => Ok(()),
        PatchState::Patched | PatchState::PatchDamaged => bail!(
            "game is already patched.\n\
             Backup: {}",
            backup_path.display()
        ),
        PatchState::PatchedMissingBackup => bail!(
            "game index is already patched by tiny-poe2smoother, but no backup was found.\n\
             {} before applying again",
            repair_hint(layout)
        ),
        PatchState::OtherInstallBackup => bail!(
            "the backup belongs to another install.\n\
             Select that install and Restore it first"
        ),
        PatchState::ForeignEdit => bail!(
            "another tool changed the game files.\n{}",
            repair_steps(layout)
        ),
    }
}

pub fn backup_entries() -> Result<(PathBuf, Vec<BackupEntry>)> {
    let backup = BackupStore::from_default_location()?;
    Ok((backup.path().to_path_buf(), backup.entries()?))
}

pub fn find_paths(
    game_dir: Option<PathBuf>,
    query: &str,
    limit: usize,
) -> Result<Vec<PathSearchResult>> {
    let game_dir = resolve_game_dir(game_dir)?;
    let mut store = BundleStore::new(&game_dir);
    let index = store.open_shared_index()?;
    let query = query.to_ascii_lowercase();

    Ok(index
        .paths()
        .iter()
        .filter(|path| path.to_ascii_lowercase().contains(&query))
        .take(limit)
        .map(|path| PathSearchResult {
            path: path.to_string(),
            has_record: index.file_by_path(path).is_some(),
        })
        .collect())
}

/// Skips `specific_skill_stat_descriptions/`, which only repeats ids from `stat_descriptions.csd`.
pub fn load_stat_catalog(game_dir: Option<PathBuf>) -> Result<Vec<StatCatalogEntry>> {
    crate::timing!("load_stat_catalog_total");
    const PREFIX: &str = "data/statdescriptions/";
    let game_dir = resolve_game_dir(game_dir)?;
    let mut store = BundleStore::new(&game_dir);
    let index = store.open_shared_index()?;
    let entries = index.matching_paths_by(|path| {
        let normalized = path.replace('\\', "/").to_ascii_lowercase();
        normalized
            .strip_prefix(PREFIX)
            .is_some_and(|rest| rest.ends_with(".csd") && !rest.contains('/'))
    });
    let files: Vec<_> = entries.iter().map(|entry| entry.file).collect();
    let by_hash = store.read_files_batch(&index, &files)?;

    let parsed: Vec<Vec<StatCatalogEntry>> = files
        .par_iter()
        .map(|file| {
            let Some(bytes) = by_hash.get(&file.hash) else {
                return Vec::new();
            };
            let Ok(text) = crate::patches::decode_utf16(bytes) else {
                return Vec::new();
            };
            parse_stat_catalog(&text)
        })
        .collect();

    let mut seen = HashSet::new();
    let mut catalog: Vec<StatCatalogEntry> = parsed
        .into_iter()
        .flatten()
        .filter(|entry| seen.insert(entry.stat_id.clone()))
        .collect();
    catalog.sort_by(|a, b| a.stat_id.cmp(&b.stat_id));
    Ok(catalog)
}

pub fn load_effect_skill_catalog(
    game_dir: Option<PathBuf>,
) -> Result<Vec<EffectSkillCatalogEntry>> {
    crate::timing!("load_effect_skill_catalog_total");
    let game_dir = resolve_game_dir(game_dir)?;
    let mut store = BundleStore::new(&game_dir);
    let index = store.open_shared_index()?;
    skill_catalog_from_index(&store, &index)
}

/// Uses the Skills tab's ownership rules, so no folder appears in both tabs.
pub fn load_other_effect_catalog(
    game_dir: Option<PathBuf>,
) -> Result<Vec<OtherEffectCatalogEntry>> {
    let game_dir = resolve_game_dir(game_dir)?;
    let mut store = BundleStore::new(&game_dir);
    let index = store.open_shared_index()?;
    let skills = skill_catalog_from_index(&store, &index)?;
    Ok(build_other_effect_catalog(index.paths(), &skills))
}

fn skill_catalog_from_index(
    store: &BundleStore,
    index: &BundleIndex,
) -> Result<Vec<EffectSkillCatalogEntry>> {
    let activeskills = store
        .read_file(index, ACTIVESKILLS_DATC64_PATH)
        .context("read activeskills.datc64")?;
    let actiontypes = store
        .read_file(index, ACTIONTYPES_DATC64_PATH)
        .context("read actiontypes.datc64")?;
    let item_visual_effects = store.read_file(index, ITEM_VISUAL_EFFECT_DATC64_PATH).ok();
    let miscanimated = store
        .read_file(index, "data/balance/miscanimated.datc64")
        .ok();

    build_effect_skill_catalog(
        &activeskills,
        &actiontypes,
        item_visual_effects.as_deref(),
        miscanimated.as_deref(),
        index.paths(),
    )
    .ok_or_else(|| anyhow!("could not parse active skill effect catalog"))
}

/// Reads every monster metadata file, so the GUI loads it only when its tab opens.
pub fn load_monster_effect_catalog(
    game_dir: Option<PathBuf>,
) -> Result<Vec<MonsterEffectCatalogEntry>> {
    crate::timing!("load_monster_effect_catalog_total");
    let game_dir = resolve_game_dir(game_dir)?;
    let mut store = BundleStore::new(&game_dir);
    let index = store.open_shared_index()?;
    build_monster_effect_catalog(&store, &index)
}

pub fn inspect_path(
    game_dir: Option<PathBuf>,
    path: &str,
    byte_limit: usize,
) -> Result<InspectedPath> {
    let game_dir = resolve_game_dir(game_dir)?;
    let mut store = BundleStore::new(&game_dir);
    let index = store.open_shared_index()?;
    let bytes = store.read_file(&index, path)?;
    let limited = bytes.iter().take(byte_limit).copied().collect::<Vec<_>>();
    let text_preview = if bytes.starts_with(&[0xff, 0xfe]) {
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
            .collect();
        String::from_utf16(&units)
            .ok()
            .map(|text| text.chars().take(byte_limit).collect())
    } else {
        std::str::from_utf8(&bytes)
            .ok()
            .map(|text| text.chars().take(byte_limit).collect())
    };

    Ok(InspectedPath {
        path: path.to_string(),
        size: bytes.len(),
        bytes: limited,
        text_preview,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bundle::pack_uncompressed_bundle;
    use std::fs;

    fn restore_backup_with_store(game_dir: PathBuf, backup: &BackupStore) -> Result<RestoreReport> {
        restore_with_consent(game_dir, backup, None)
    }

    #[test]
    fn patch_state_classifies_backup_and_index_combinations() {
        assert_eq!(classify_patch_state(false, false, false), PatchState::Clean);
        assert_eq!(classify_patch_state(true, true, false), PatchState::Patched);
        assert_eq!(
            classify_patch_state(true, false, false),
            PatchState::StaleBackup
        );
        assert_eq!(
            classify_patch_state(false, true, false),
            PatchState::PatchedMissingBackup
        );
        for has_backup in [false, true] {
            for ours in [false, true] {
                assert_eq!(
                    classify_patch_state(has_backup, ours, true),
                    PatchState::ForeignEdit
                );
            }
        }
    }

    #[test]
    fn index_marks_tell_our_bundles_from_other_tools() {
        let cases: [(&[&str], (bool, bool)); 8] = [
            (&[], (false, false)),
            (&["TinyPoe2Smoother/0"], (true, false)),
            (&["TinyPoe2Smoother_0"], (true, false)),
            (&["Folders/TinyPoe2Smoother_0"], (true, false)),
            (&["LibGGPK3/0"], (false, true)),
            (&["Folders/PoeRedux_0"], (false, true)),
            (&["TinyPoe2Smoother/0", "Folders/PoeRedux_3"], (true, true)),
            (
                &["Folders/data.dat", "Tiny.V0.1", "Streaming/Folders/audio/x"],
                (false, false),
            ),
        ];
        for (names, marks) in cases {
            let raw = decompress_bundle(&test_index_bytes(names)).unwrap();
            let index = BundleIndex::parse(raw).unwrap();
            assert_eq!(
                (index_is_patched(&index), index_has_foreign_bundle(&index)),
                marks,
                "{names:?}"
            );
        }
    }

    #[test]
    fn restore_removes_obsolete_backup_when_index_is_clean() {
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        fs::create_dir_all(game.join("Bundles2")).unwrap();
        fs::write(game.join("Bundles2/_.index.bin"), test_index_bytes(&[])).unwrap();
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
        backup
            .ensure_original_bytes(
                &game,
                &[(
                    PathBuf::from("Bundles2/_.index.bin"),
                    test_index_bytes(&["TinyPoe2Smoother/0"]),
                )],
            )
            .unwrap();

        let report = restore_backup_with_store(game, &backup).unwrap();

        assert_eq!(report.restored_files, 0);
        assert!(report.backup_removed);
        assert!(!backup.has_backup());
    }

    #[test]
    fn apply_and_restore_round_trip_both_layouts() {
        for layout in [InstallLayout::LooseBundles, InstallLayout::ContentGgpk] {
            let temp = tempfile::tempdir().unwrap();
            let game = temp.path().join("game");
            let (source, path, original_data) = write_shadow_fixture(&game, layout);
            let original_source = fs::read(&source).unwrap();
            let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
            let request = PatchRequest {
                game_dir: Some(game.clone()),
                patches: vec![PatchId::Shadow],
                params: PatchParams::default(),
                forget_backup_of: None,
            };
            let report = apply_patches_with_store(request.clone(), &backup).unwrap();
            assert_eq!(report.changed_files, 1);
            assert!(backup.has_backup());
            {
                let mut store = BundleStore::new(&game);
                let index = store.open_index().unwrap();
                assert!(index_is_patched(&index));
                let patched = store.read_file(&index, path).unwrap();
                assert_eq!(
                    crate::patches::decode_utf16(&patched).unwrap(),
                    "{\"shadows_enabled\": false}"
                );
            }
            assert_eq!(
                apply_patches_with_store(request, &backup)
                    .unwrap()
                    .changed_files,
                1
            );

            let restored = restore_backup_with_store(game.clone(), &backup).unwrap();
            assert_eq!(restored.restored_files, 1);
            assert!(restored.backup_removed);
            assert!(!backup.has_backup());
            assert_eq!(fs::read(&source).unwrap(), original_source);
            assert!(!game.join("Bundles2/TinyPoe2Smoother").exists());
            let mut store = BundleStore::new(&game);
            let index = store.open_index().unwrap();
            assert!(!index_is_patched(&index));
            assert_eq!(store.read_file(&index, path).unwrap(), original_data);
        }
    }

    fn write_shadow_fixture(
        game: &Path,
        layout: InstallLayout,
    ) -> (PathBuf, &'static str, Vec<u8>) {
        write_env_fixture(game, layout, "{\"shadows_enabled\": true}")
    }

    fn write_env_fixture(
        game: &Path,
        layout: InstallLayout,
        text: &str,
    ) -> (PathBuf, &'static str, Vec<u8>) {
        let path = "metadata/environmentsettings/test.env";
        let original_data = utf16_bom(text);
        let source = write_fixture_files(game, layout, &[(path, &original_data)]);
        (source, path, original_data)
    }

    fn utf16_bom(text: &str) -> Vec<u8> {
        format!("\u{feff}{text}")
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect()
    }

    fn write_fixture_files(game: &Path, layout: InstallLayout, files: &[(&str, &[u8])]) -> PathBuf {
        use crate::bundle::store_tests::write_test_ggpk_files;
        fs::create_dir_all(game).unwrap();
        let (index_bytes, bundle_bytes) = patch_fixture(files);
        match layout {
            InstallLayout::LooseBundles => {
                fs::create_dir_all(game.join("Bundles2")).unwrap();
                fs::write(game.join("Bundles2/_.index.bin"), &index_bytes).unwrap();
                fs::write(game.join("Bundles2/Base.bundle.bin"), &bundle_bytes).unwrap();
                game.join("Bundles2/_.index.bin")
            }
            InstallLayout::ContentGgpk => {
                write_test_ggpk_files(
                    &game.join("Content.ggpk"),
                    "Bundles2",
                    &[
                        ("_.index.bin", &index_bytes),
                        ("Base.bundle.bin", &bundle_bytes),
                    ],
                );
                game.join("Content.ggpk")
            }
        }
    }

    #[test]
    fn failed_apply_that_wrote_nothing_leaves_no_backup() {
        let mut layouts = vec![InstallLayout::ContentGgpk];
        // Read-only folders still accept new files on Windows.
        if cfg!(unix) {
            layouts.push(InstallLayout::LooseBundles);
        }
        for (layout, replacing) in layouts
            .into_iter()
            .flat_map(|layout| [(layout, false), (layout, true)])
        {
            let temp = tempfile::tempdir().unwrap();
            let game = temp.path().join("game");
            let (source, _, _) = write_shadow_fixture(&game, layout);
            let locked = match layout {
                InstallLayout::ContentGgpk => source.clone(),
                InstallLayout::LooseBundles => game.join("Bundles2"),
            };
            let original = fs::read(&source).unwrap();
            let mut permissions = fs::metadata(&locked).unwrap().permissions();
            permissions.set_readonly(true);
            fs::set_permissions(&locked, permissions.clone()).unwrap();
            let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
            let request = PatchRequest {
                game_dir: Some(game.clone()),
                patches: vec![PatchId::Shadow],
                params: PatchParams::default(),
                forget_backup_of: None,
            };

            let err = if replacing {
                apply_under_lock(request, &backup, true)
            } else {
                apply_patches_with_store(request, &backup)
            }
            .unwrap_err();

            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            fs::set_permissions(&locked, permissions).unwrap();
            assert_eq!(
                format!("{err:#}").contains("Nothing was changed"),
                !replacing,
                "{err:#}"
            );
            if layout == InstallLayout::LooseBundles {
                assert!(format!("{err:#}").contains("failed to create"), "{err:#}");
            }
            assert!(!backup.has_backup());
            assert_eq!(fs::read(&source).unwrap(), original);
        }
    }

    fn env_request(game: &Path, patch: PatchId) -> PatchRequest {
        PatchRequest {
            game_dir: Some(game.to_path_buf()),
            patches: vec![patch],
            params: PatchParams::default(),
            forget_backup_of: None,
        }
    }

    #[test]
    fn apply_replaces_a_patch_with_a_different_selection_both_layouts() {
        for layout in [InstallLayout::LooseBundles, InstallLayout::ContentGgpk] {
            let temp = tempfile::tempdir().unwrap();
            let game = temp.path().join("game");
            let (source, path, original_data) = write_env_fixture(
                &game,
                layout,
                "{\"shadows_enabled\": true, \"directional_light\": {}}",
            );
            let original_source = fs::read(&source).unwrap();
            let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
            apply_patches_with_store(env_request(&game, PatchId::Shadow), &backup).unwrap();

            let report =
                apply_patches_with_store(env_request(&game, PatchId::Light), &backup).unwrap();

            assert_eq!(report.changed_files, 1);
            {
                let mut store = BundleStore::new(&game);
                let index = store.open_index().unwrap();
                assert!(index_is_patched(&index));
                let patched = store.read_file(&index, path).unwrap();
                assert_eq!(
                    crate::patches::decode_utf16(&patched).unwrap(),
                    "{\"shadows_enabled\": true, \"xirectional_light\": {}}"
                );
            }
            let restored = restore_backup_with_store(game.clone(), &backup).unwrap();
            assert_eq!(restored.restored_files, 1);
            assert!(!backup.has_backup());
            assert_eq!(fs::read(&source).unwrap(), original_source);
            assert!(!game.join("Bundles2/TinyPoe2Smoother").exists());
            let mut store = BundleStore::new(&game);
            let index = store.open_index().unwrap();
            assert_eq!(store.read_file(&index, path).unwrap(), original_data);
        }
    }

    #[test]
    fn apply_on_a_patched_game_refuses_a_busy_backup_without_writing() {
        for layout in [InstallLayout::LooseBundles, InstallLayout::ContentGgpk] {
            let temp = tempfile::tempdir().unwrap();
            let game = temp.path().join("game");
            let (source, _, _) = write_shadow_fixture(&game, layout);
            let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
            apply_patches_with_store(env_request(&game, PatchId::Shadow), &backup).unwrap();
            let patched = fs::read(&source).unwrap();
            let saved = fs::read(backup.path()).unwrap();
            let lock = backup.lock().unwrap();

            let err =
                apply_patches_with_store(env_request(&game, PatchId::Light), &backup).unwrap_err();

            drop(lock);
            assert!(
                err.to_string().contains("Another Apply or Restore"),
                "{err:#}"
            );
            assert_eq!(fs::read(&source).unwrap(), patched);
            assert_eq!(fs::read(backup.path()).unwrap(), saved);
        }
    }

    #[test]
    fn failed_apply_after_removing_the_old_patch_says_so() {
        for layout in [InstallLayout::LooseBundles, InstallLayout::ContentGgpk] {
            let temp = tempfile::tempdir().unwrap();
            let game = temp.path().join("game");
            let (source, _, _) = write_shadow_fixture(&game, layout);
            let original_source = fs::read(&source).unwrap();
            let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
            apply_patches_with_store(env_request(&game, PatchId::Shadow), &backup).unwrap();

            let err =
                apply_patches_with_store(env_request(&game, PatchId::Light), &backup).unwrap_err();

            let err = format!("{err:#}");
            assert!(err.contains("produced no changes"), "{err}");
            assert!(err.starts_with(PATCH_REMOVED), "{err}");
            assert!(!err.contains("already patched"), "{err}");
            assert!(!err.contains("Nothing was changed"), "{err}");
            assert!(!backup.has_backup());
            assert_eq!(fs::read(&source).unwrap(), original_source);
            assert!(!game.join("Bundles2/TinyPoe2Smoother").exists());
        }
    }

    #[test]
    fn apply_stays_blocked_when_the_backup_is_missing() {
        for layout in [InstallLayout::LooseBundles, InstallLayout::ContentGgpk] {
            let temp = tempfile::tempdir().unwrap();
            let game = temp.path().join("game");
            let (source, _, _) = write_shadow_fixture(&game, layout);
            let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
            apply_patches_with_store(env_request(&game, PatchId::Shadow), &backup).unwrap();
            backup.remove().unwrap();
            let patched = fs::read(&source).unwrap();

            let err =
                apply_patches_with_store(env_request(&game, PatchId::Light), &backup).unwrap_err();

            assert!(
                format!("{err:#}").contains("no backup was found"),
                "{err:#}"
            );
            assert_eq!(fs::read(&source).unwrap(), patched);
            assert!(!backup.has_backup());
        }
    }

    #[test]
    fn restore_clears_a_cut_off_backup_on_an_unpatched_install() {
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        write_shadow_fixture(&game, InstallLayout::LooseBundles);
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
        let index = fs::read(game.join("Bundles2/_.index.bin")).unwrap();
        backup
            .ensure_original_bytes(&game, &[(PathBuf::from("Bundles2/_.index.bin"), index)])
            .unwrap();
        let len = fs::metadata(backup.path()).unwrap().len();
        fs::OpenOptions::new()
            .write(true)
            .open(backup.path())
            .unwrap()
            .set_len(len - 4)
            .unwrap();
        assert!(backup.entries().unwrap().is_empty());

        let report = restore_backup_with_store(game, &backup).unwrap();

        assert!(report.backup_removed);
        assert!(!backup.has_backup());
    }

    #[cfg(unix)]
    #[test]
    fn failed_steam_apply_removes_the_generated_folder() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        write_shadow_fixture(&game, InstallLayout::LooseBundles);
        let generated = game.join("Bundles2/TinyPoe2Smoother");
        fs::create_dir_all(&generated).unwrap();
        fs::set_permissions(&generated, fs::Permissions::from_mode(0o555)).unwrap();
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
        let request = PatchRequest {
            game_dir: Some(game),
            patches: vec![PatchId::Shadow],
            params: PatchParams::default(),
            forget_backup_of: None,
        };

        let err = apply_patches_with_store(request, &backup).unwrap_err();

        assert!(
            format!("{err:#}").contains("Nothing was changed"),
            "{err:#}"
        );
        assert!(!backup.has_backup());
        assert!(!generated.exists());
    }

    #[cfg(unix)]
    #[test]
    fn failed_steam_apply_keeps_the_backup_when_the_folder_stays() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        write_shadow_fixture(&game, InstallLayout::LooseBundles);
        let bundles2 = game.join("Bundles2");
        fs::create_dir_all(bundles2.join("TinyPoe2Smoother")).unwrap();
        fs::set_permissions(&bundles2, fs::Permissions::from_mode(0o555)).unwrap();
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
        let request = PatchRequest {
            game_dir: Some(game.clone()),
            patches: vec![PatchId::Shadow],
            params: PatchParams::default(),
            forget_backup_of: None,
        };

        let err = apply_patches_with_store(request, &backup).unwrap_err();

        fs::set_permissions(&bundles2, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(
            format!("{err:#}").contains("Restore to clean up"),
            "{err:#}"
        );
        assert!(backup.has_backup());
        restore_backup_with_store(game, &backup).unwrap();
        assert!(!bundles2.join("TinyPoe2Smoother").exists());
        assert!(!backup.has_backup());
    }

    fn patch_fixture(files: &[(&str, &[u8])]) -> (Vec<u8>, Vec<u8>) {
        let mut paths = Vec::new();
        let mut records = Vec::new();
        let mut data = Vec::new();
        for (path, bytes) in files {
            paths.extend_from_slice(&1u32.to_le_bytes());
            paths.extend_from_slice(path.as_bytes());
            paths.push(0);
            records.extend_from_slice(&crate::bundle::filepath_hash(path).to_le_bytes());
            records.extend_from_slice(&0u32.to_le_bytes());
            records.extend_from_slice(&(data.len() as u32).to_le_bytes());
            records.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            data.extend_from_slice(bytes);
        }
        let mut raw = 1u32.to_le_bytes().to_vec();
        raw.extend_from_slice(&4u32.to_le_bytes());
        raw.extend_from_slice(b"Base");
        raw.extend_from_slice(&(data.len() as u32).to_le_bytes());
        raw.extend_from_slice(&(files.len() as u32).to_le_bytes());
        raw.extend_from_slice(&records);
        raw.extend_from_slice(&1u32.to_le_bytes());
        raw.extend_from_slice(&0x07E47507B4A92E53u64.to_le_bytes());
        raw.extend_from_slice(&0u32.to_le_bytes());
        raw.extend_from_slice(&(paths.len() as u32).to_le_bytes());
        raw.extend_from_slice(&0u32.to_le_bytes());
        raw.extend_from_slice(&pack_uncompressed_bundle(&paths).unwrap());
        (
            pack_uncompressed_bundle(&raw).unwrap(),
            pack_uncompressed_bundle(&data).unwrap(),
        )
    }

    #[test]
    fn apply_and_restore_reject_a_busy_backup_without_writing() {
        let temp = tempfile::tempdir().unwrap();
        let game = fake_install(temp.path(), "game");
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
        let original = fs::read(game.join("Bundles2/_.index.bin")).unwrap();
        let lock = backup.lock().unwrap();
        let request = PatchRequest {
            game_dir: Some(game.clone()),
            patches: vec![PatchId::Shadow],
            params: PatchParams::default(),
            forget_backup_of: None,
        };
        assert!(
            apply_patches_with_store(request, &backup)
                .unwrap_err()
                .to_string()
                .contains("Another Apply or Restore")
        );
        assert!(
            restore_backup_with_store(game.clone(), &backup)
                .unwrap_err()
                .to_string()
                .contains("Another Apply or Restore")
        );
        assert_eq!(
            fs::read(game.join("Bundles2/_.index.bin")).unwrap(),
            original
        );
        assert!(!backup.has_backup());
        drop(lock);
        assert!(backup.lock().is_ok());
    }

    #[test]
    fn ggpk_restore_counts_the_restored_index() {
        use crate::bundle::store_tests::{patch_test_ggpk, write_test_ggpk_files};
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        let original = test_index_bytes(&[]);
        write_test_ggpk_files(
            &game.join("Content.ggpk"),
            "Bundles2",
            &[("_.index.bin", original.as_slice())],
        );
        let meta = patch_test_ggpk(
            &game,
            "Folders/TinyPoe2Smoother_0",
            &test_index_bytes(&["Folders/TinyPoe2Smoother_0"]),
        );
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
        backup.ensure_ggpk_backup_meta(&game, meta).unwrap();

        let report = restore_backup_with_store(game.clone(), &backup).unwrap();

        assert_eq!(report.restored_files, 1);
        assert!(report.backup_removed);
        assert!(!backup.has_backup());
        assert_eq!(
            BundleStore::new(&game).read_index_bytes().unwrap(),
            original
        );
    }

    fn patched_test_ggpk(
        root: &Path,
        original_index: &[u8],
    ) -> (PathBuf, BackupStore, crate::backup::GgpkBackupMeta) {
        use crate::bundle::store_tests::{patch_test_ggpk, write_test_ggpk_files};
        let game = root.join("game");
        fs::create_dir_all(&game).unwrap();
        write_test_ggpk_files(
            &game.join("Content.ggpk"),
            "Bundles2",
            &[("_.index.bin", original_index)],
        );
        let meta = patch_test_ggpk(
            &game,
            "Folders/TinyPoe2Smoother_0",
            &test_index_bytes(&["Folders/TinyPoe2Smoother_0"]),
        );
        let backup = BackupStore::for_path(root.join("poe2.bak"));
        backup.ensure_ggpk_backup_meta(&game, meta).unwrap();
        (game, backup, meta)
    }

    fn assert_restore_refused(game: &Path, backup: &BackupStore) {
        let before = fs::read(game.join("Content.ggpk")).unwrap();
        let saved = fs::read(backup.path()).unwrap();
        let err = restore_backup_with_store(game.to_path_buf(), backup).unwrap_err();
        let steps = repair_steps(InstallLayout::ContentGgpk);
        assert!(format!("{err:#}").contains(steps), "{err:#}");
        let err = apply_patches_with_store(env_request(game, PatchId::Shadow), backup).unwrap_err();
        assert!(format!("{err:#}").contains(steps), "{err:#}");
        assert!(!format!("{err:#}").contains(PATCH_REMOVED), "{err:#}");
        assert_eq!(fs::read(backup.path()).unwrap(), saved);
        assert_eq!(fs::read(game.join("Content.ggpk")).unwrap(), before);
    }

    #[test]
    fn ggpk_restore_refuses_when_bundles2_no_longer_points_at_the_patch() {
        use std::io::{Read, Seek, SeekFrom, Write};
        let temp = tempfile::tempdir().unwrap();
        let (game, backup, meta) = patched_test_ggpk(temp.path(), &test_index_bytes(&[]));
        let mut file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(game.join("Content.ggpk"))
            .unwrap();
        let mut pointer = [0u8; 8];
        file.seek(SeekFrom::Start(meta.bundles2_offset_pos))
            .unwrap();
        file.read_exact(&mut pointer).unwrap();
        let mut pdir = vec![0u8; (meta.appended_end - u64::from_le_bytes(pointer)) as usize];
        file.seek(SeekFrom::Start(u64::from_le_bytes(pointer)))
            .unwrap();
        file.read_exact(&mut pdir).unwrap();
        let moved = file.seek(SeekFrom::End(0)).unwrap();
        file.write_all(&pdir).unwrap();
        file.seek(SeekFrom::Start(meta.bundles2_offset_pos))
            .unwrap();
        file.write_all(&moved.to_le_bytes()).unwrap();
        drop(file);

        assert_restore_refused(&game, &backup);
    }

    #[test]
    fn ggpk_restore_refuses_when_the_original_bundles2_is_gone() {
        use std::io::{Seek, SeekFrom, Write};
        let temp = tempfile::tempdir().unwrap();
        let (game, backup, meta) = patched_test_ggpk(temp.path(), &test_index_bytes(&[]));
        let mut file = fs::OpenOptions::new()
            .write(true)
            .open(game.join("Content.ggpk"))
            .unwrap();
        file.seek(SeekFrom::Start(meta.original_bundles2_offset + 4))
            .unwrap();
        file.write_all(b"FREE").unwrap();
        drop(file);

        assert_restore_refused(&game, &backup);
    }

    #[test]
    fn ggpk_restore_refuses_when_the_original_index_is_patched() {
        for names in [
            &["LibGGPK3/0"][..],
            &["Folders/PoeRedux_0"],
            &["TinyPoe2Smoother_0"],
            &["Folders/TinyPoe2Smoother_0"],
        ] {
            let temp = tempfile::tempdir().unwrap();
            let (game, backup, _) = patched_test_ggpk(temp.path(), &test_index_bytes(names));

            assert_restore_refused(&game, &backup);
        }
    }

    fn state_of(game: &Path, backup: &BackupStore) -> (PatchState, Option<PathBuf>) {
        let _slot = crate::bundle::store_tests::SHARED_SLOT_TESTS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let cache_dir = game.with_file_name("index-cache");
        let status =
            load_status_with_store(Some(game.to_path_buf()), backup, Some(cache_dir.clone()))
                .unwrap();
        BundleStore::flush_cache_writes();
        BundleStore::new_with_cache_dir(game.to_path_buf(), cache_dir).clear_cache();
        (status.patch_state, status.backup_owner)
    }

    fn ggpk_meta_of(backup: &BackupStore) -> crate::backup::GgpkBackupMeta {
        ggpk_backup_meta(&backup.entries().unwrap())
            .unwrap()
            .unwrap()
    }

    #[test]
    fn a_patch_missing_its_bundle_is_damaged_unless_another_state_comes_first() {
        use crate::bundle::store_tests::{
            launcher_drops_flat_bundle, launcher_drops_generated_bundle, patch_test_ggpk,
            patch_test_ggpk_flat,
        };
        let ours = &["Folders/TinyPoe2Smoother_0"][..];
        let flat = &["TinyPoe2Smoother_0"][..];
        for (names, owner, expected) in [
            (ours, Some("game"), PatchState::PatchDamaged),
            (flat, Some("game"), PatchState::PatchDamaged),
            (ours, None, PatchState::PatchedMissingBackup),
            (
                &["Folders/TinyPoe2Smoother_0", "Folders/PoeRedux_0"],
                Some("game"),
                PatchState::ForeignEdit,
            ),
            (ours, Some("other"), PatchState::OtherInstallBackup),
        ] {
            let temp = tempfile::tempdir().unwrap();
            let game = temp.path().join("game");
            write_shadow_fixture(&game, InstallLayout::ContentGgpk);
            let meta = if names == flat {
                patch_test_ggpk_flat(&game, "TinyPoe2Smoother_0", &test_index_bytes(names))
            } else {
                patch_test_ggpk(
                    &game,
                    "Folders/TinyPoe2Smoother_0",
                    &test_index_bytes(names),
                )
            };
            let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
            if let Some(owner) = owner {
                let owner = if owner == "game" {
                    game.clone()
                } else {
                    fake_install(temp.path(), owner)
                };
                backup.ensure_ggpk_backup_meta(&owner, meta).unwrap();
            }
            if expected == PatchState::PatchDamaged {
                assert_eq!(state_of(&game, &backup).0, PatchState::Patched);
            }

            if names == flat {
                launcher_drops_flat_bundle(&game);
            } else {
                launcher_drops_generated_bundle(&game);
            }

            assert_eq!(state_of(&game, &backup).0, expected, "{names:?} {owner:?}");
        }
    }

    #[test]
    fn restore_or_apply_repairs_a_damaged_patch() {
        use crate::bundle::store_tests::launcher_drops_generated_bundle;
        for apply in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let game = temp.path().join("game");
            let (source, path, original_data) =
                write_shadow_fixture(&game, InstallLayout::ContentGgpk);
            let original_index = BundleStore::new(&game).read_index_bytes().unwrap();
            let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
            apply_patches_with_store(env_request(&game, PatchId::Shadow), &backup).unwrap();
            launcher_drops_generated_bundle(&game);
            let damaged_len = fs::metadata(&source).unwrap().len();
            assert_eq!(damaged_len, ggpk_meta_of(&backup).appended_end);
            assert_eq!(state_of(&game, &backup).0, PatchState::PatchDamaged);
            assert!(PatchState::PatchDamaged.can_restore());

            let expected = if apply {
                apply_patches_with_store(env_request(&game, PatchId::Shadow), &backup).unwrap();
                assert_eq!(ggpk_meta_of(&backup).appended_start, damaged_len);
                assert_eq!(state_of(&game, &backup).0, PatchState::Patched);
                utf16_bom("{\"shadows_enabled\": false}")
            } else {
                let report = restore_backup_with_store(game.clone(), &backup).unwrap();
                assert_eq!(report.restored_files, 1);
                assert_eq!(
                    BundleStore::new(&game).read_index_bytes().unwrap(),
                    original_index
                );
                assert_eq!(fs::metadata(&source).unwrap().len(), damaged_len);
                assert_eq!(state_of(&game, &backup).0, PatchState::Clean);
                original_data
            };
            let mut store = BundleStore::new(&game);
            let index = store.open_index().unwrap();
            assert_eq!(store.read_file(&index, path).unwrap(), expected);
        }
    }

    #[test]
    fn apply_keeps_the_pointer_when_game_data_changes_during_the_append() {
        use crate::bundle::store_tests::{
            before_recheck, live_bundles2_offset, read_ggpk_file, retag_live_folders,
            update_live_folders,
        };
        let read = |game: &Path, path: &str| {
            let mut store = BundleStore::new(game);
            let index = store.open_index().unwrap();
            (
                store.read_file(&index, path).unwrap(),
                read_ggpk_file(game, "Bundles2/Folders/Data.bundle.bin"),
            )
        };
        type Change = fn(&Path);
        let changes: [(Change, bool, &[u8]); 2] = [
            (retag_live_folders, false, b"folder-data"),
            (update_live_folders, true, b"updated"),
        ];
        for (change, appended, folder_data) in changes {
            let temp = tempfile::tempdir().unwrap();
            let game = temp.path().join("game");
            let (source, path, original_data) =
                write_shadow_fixture(&game, InstallLayout::ContentGgpk);
            let original_len = fs::metadata(&source).unwrap().len();
            let bundles2 = live_bundles2_offset(&game);
            let backup = BackupStore::for_path(temp.path().join("poe2.bak"));

            before_recheck(change);
            let err =
                apply_patches_with_store(env_request(&game, PatchId::Shadow), &backup).unwrap_err();

            assert!(
                format!("{err:#}").contains("changed while patching"),
                "{err:#}"
            );
            assert_eq!(live_bundles2_offset(&game), bundles2);
            assert_eq!(read(&game, path), (original_data, folder_data.to_vec()));
            assert_eq!(state_of(&game, &backup).0, PatchState::StaleBackup);
            let appended_end = ggpk_meta_of(&backup).appended_end;
            let len = fs::metadata(&source).unwrap().len();
            assert_eq!(len > appended_end, appended);
            restore_backup_with_store(game.clone(), &backup).unwrap();
            assert_eq!(state_of(&game, &backup).0, PatchState::Clean);
            if !appended {
                assert_eq!(fs::metadata(&source).unwrap().len(), original_len);
            }
            apply_patches_with_store(env_request(&game, PatchId::Shadow), &backup).unwrap();
            assert_eq!(state_of(&game, &backup).0, PatchState::Patched);
            assert_eq!(
                read(&game, path).0,
                utf16_bom("{\"shadows_enabled\": false}")
            );
        }
    }

    #[test]
    fn a_damaged_patch_restore_cannot_undo_shows_the_repair_steps() {
        use crate::bundle::store_tests::{
            launcher_drops_generated_bundle, update_live_folders, update_original_folders,
        };
        for game_update in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let (game, backup, meta) = patched_test_ggpk(temp.path(), &test_index_bytes(&[]));
            launcher_drops_generated_bundle(&game);
            if game_update {
                update_live_folders(&game);
            } else {
                update_original_folders(&game, meta);
            }
            assert_eq!(state_of(&game, &backup).0, PatchState::PatchDamaged);

            assert_restore_refused(&game, &backup);
        }
    }

    #[test]
    fn a_flat_patch_of_older_versions_restores_or_gets_replaced() {
        use crate::bundle::store_tests::patch_test_ggpk_flat;
        for replace in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let game = temp.path().join("game");
            let (source, path, _) = write_shadow_fixture(&game, InstallLayout::ContentGgpk);
            let original = fs::read(&source).unwrap();
            let meta = patch_test_ggpk_flat(
                &game,
                "TinyPoe2Smoother_0",
                &test_index_bytes(&["TinyPoe2Smoother_0"]),
            );
            let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
            backup.ensure_ggpk_backup_meta(&game, meta).unwrap();
            assert_eq!(state_of(&game, &backup).0, PatchState::Patched);

            if replace {
                apply_patches_with_store(env_request(&game, PatchId::Shadow), &backup).unwrap();
                let saved = ggpk_meta_of(&backup);
                assert!(saved.folders.is_some());
                assert_eq!(saved.appended_start, original.len() as u64);
                let mut store = BundleStore::new(&game);
                let index = store.open_index().unwrap();
                assert!(index.has_bundle_prefix("Folders/TinyPoe2Smoother_"));
                assert!(!index.has_bundle_prefix("TinyPoe2Smoother_"));
                assert_eq!(
                    store.read_file(&index, path).unwrap(),
                    utf16_bom("{\"shadows_enabled\": false}")
                );
            }
            let restored = restore_backup_with_store(game.clone(), &backup).unwrap();
            assert_eq!(restored.restored_files, 1);
            assert_eq!(fs::read(&source).unwrap(), original, "replace {replace}");
        }
    }

    const OTHER_TOOL_INDEXES: [&[&str]; 4] = [
        &["LibGGPK3/0"],
        &["Folders/PoeRedux_0"],
        &["TinyPoe2Smoother/0", "LibGGPK3/0"],
        &["TinyPoe2Smoother_0", "Folders/PoeRedux_3"],
    ];

    fn files_under(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut files = Vec::new();
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files.extend(files_under(&path));
            } else {
                let bytes = fs::read(&path).unwrap();
                files.push((path, bytes));
            }
        }
        files.sort();
        files
    }

    fn assert_other_tool_refused(game: &Path, backup: &BackupStore, layout: InstallLayout) {
        put_video(game, HIDDEN_VIDEO);
        let snapshot = || (files_under(game), fs::read(backup.path()).ok());
        let before = snapshot();
        assert_eq!(state_of(game, backup), (PatchState::ForeignEdit, None));
        let check = |err: anyhow::Error| {
            let err = format!("{err:#}");
            assert!(err.contains("another tool changed the game files"), "{err}");
            assert!(err.contains(repair_steps(layout)), "{err}");
            assert!(!err.contains(PATCH_REMOVED), "{err}");
            assert!(
                !err.contains("LibGGPK") && !err.contains("PoeRedux"),
                "{err}"
            );
        };

        let restore = restore_backup_with_store(game.to_path_buf(), backup);
        if before.1.is_some() {
            check(restore.unwrap_err());
        } else {
            assert_eq!(restore.unwrap().restored_files, 0);
        }
        check(apply_patches_with_store(env_request(game, PatchId::Shadow), backup).unwrap_err());
        assert_eq!(snapshot(), before);
    }

    const VIDEO: &str = "Art/Videos/Loading.bk2";
    const HIDDEN_VIDEO: &str = "Art/Videos/Loading.bk2.tps-off";
    const VIDEO_BYTES: &[u8] = b"KB2j loading video";
    const LOADING_UI: &str = "metadata/ui/loadingstate/arealoadingscreen.ui";

    fn put_video(game: &Path, name: &str) {
        fs::create_dir_all(game.join("Art/Videos")).unwrap();
        fs::write(game.join(name), VIDEO_BYTES).unwrap();
    }

    fn video_files(game: &Path) -> [Option<Vec<u8>>; 2] {
        [VIDEO, HIDDEN_VIDEO].map(|name| fs::read(game.join(name)).ok())
    }

    fn shown() -> [Option<Vec<u8>>; 2] {
        [Some(VIDEO_BYTES.to_vec()), None]
    }

    fn hidden() -> [Option<Vec<u8>>; 2] {
        [None, Some(VIDEO_BYTES.to_vec())]
    }

    fn write_loading_fixture(game: &Path, layout: InstallLayout) -> PathBuf {
        use crate::patches::transform_tests::{AREA_LOADING_SCREEN, gear_dds, gear_header};
        let ui = utf16_bom(AREA_LOADING_SCREEN);
        let (dds, header) = (gear_dds(), gear_header());
        let gears = "art/textures/interface/2d/2dart/uiimages/common";
        let files = [
            format!("{gears}/loadingscreengear.dds"),
            format!("{gears}/loadingscreengear.dds.header"),
            format!("{gears}/4k/loadingscreengear.dds"),
            format!("{gears}/4k/loadingscreengear.dds.header"),
        ];
        let texture = |path: &str| {
            if path.ends_with(".header") {
                header.as_slice()
            } else {
                dds.as_slice()
            }
        };
        let mut entries = vec![(LOADING_UI, ui.as_slice())];
        entries.extend(files.iter().map(|path| (path.as_str(), texture(path))));
        write_fixture_files(game, layout, &entries)
    }

    fn loading_request(game: &Path, gears: bool) -> PatchRequest {
        let mut request = env_request(game, PatchId::LoadingScreen);
        request
            .params
            .options
            .set(PatchId::LoadingScreen, "gears", gears);
        request
    }

    fn is_patched(game: &Path) -> bool {
        index_is_patched(&BundleStore::new(game).open_index().unwrap())
    }

    #[test]
    fn gears_hide_the_loading_video_and_restore_shows_it() {
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        write_loading_fixture(&game, InstallLayout::LooseBundles);
        put_video(&game, VIDEO);
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));

        let report = apply_patches_with_store(loading_request(&game, true), &backup).unwrap();

        assert_eq!(report.changed_files, 5);
        assert_eq!(report.gears_note, None);
        assert_eq!(video_files(&game), hidden());
        let restored = restore_backup_with_store(game.clone(), &backup).unwrap();
        assert_eq!(restored.restored_files, 1);
        assert_eq!(video_files(&game), shown());
        assert!(!is_patched(&game));
    }

    #[test]
    fn apply_without_gears_shows_the_loading_video() {
        for stale in [false, true] {
            for loading_row in [false, true] {
                let temp = tempfile::tempdir().unwrap();
                let game = temp.path().join("game");
                let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
                // Gears stays checked when its row is off, and must not count then.
                let request = if loading_row {
                    write_loading_fixture(&game, InstallLayout::LooseBundles);
                    loading_request(&game, false)
                } else {
                    write_shadow_fixture(&game, InstallLayout::LooseBundles);
                    let mut request = env_request(&game, PatchId::Shadow);
                    request
                        .params
                        .options
                        .set(PatchId::LoadingScreen, "gears", true);
                    request
                };
                if stale {
                    backup
                        .ensure_original_bytes(
                            &game,
                            &[(PathBuf::from("Bundles2/_.index.bin"), b"old".to_vec())],
                        )
                        .unwrap();
                }
                put_video(&game, HIDDEN_VIDEO);

                let report = apply_patches_with_store(request, &backup).unwrap();

                assert_eq!(report.gears_note, None);
                assert_eq!(
                    video_files(&game),
                    shown(),
                    "stale {stale} row {loading_row}"
                );
                assert!(is_patched(&game));
            }
        }
    }

    #[test]
    fn replacing_a_patch_leaves_the_video_as_the_new_selection_says() {
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        write_loading_fixture(&game, InstallLayout::LooseBundles);
        put_video(&game, VIDEO);
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));

        for gears in [true, false, false, true, true] {
            apply_patches_with_store(loading_request(&game, gears), &backup).unwrap();
            let expected = if gears { hidden() } else { shown() };
            assert_eq!(video_files(&game), expected, "gears {gears}");
            assert!(is_patched(&game));
        }
        restore_backup_with_store(game.clone(), &backup).unwrap();
        assert_eq!(video_files(&game), shown());
    }

    #[test]
    fn stale_restore_shows_the_loading_video() {
        let temp = tempfile::tempdir().unwrap();
        let game = fake_install(temp.path(), "game");
        put_video(&game, HIDDEN_VIDEO);
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
        backup
            .ensure_original_bytes(
                &game,
                &[(PathBuf::from("Bundles2/_.index.bin"), b"index".to_vec())],
            )
            .unwrap();

        let report = restore_backup_with_store(game.clone(), &backup).unwrap();

        assert!(report.backup_removed);
        assert_eq!(video_files(&game), shown());
    }

    #[test]
    fn gears_handle_a_missing_or_doubled_video() {
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        write_loading_fixture(&game, InstallLayout::LooseBundles);
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));

        let report = apply_patches_with_store(loading_request(&game, true), &backup).unwrap();
        assert_eq!(report.gears_note, Some(GEARS_VIDEO_MISSING));
        assert!(is_patched(&game));
        restore_backup_with_store(game.clone(), &backup).unwrap();
        assert_eq!(video_files(&game), [None, None]);
        assert!(!game.join("Art").exists());

        put_video(&game, VIDEO);
        fs::write(game.join(HIDDEN_VIDEO), b"older video").unwrap();
        let report = apply_patches_with_store(loading_request(&game, true), &backup).unwrap();
        assert_eq!(report.gears_note, None);
        assert_eq!(video_files(&game), hidden());

        put_video(&game, VIDEO);
        fs::write(game.join(HIDDEN_VIDEO), b"older video").unwrap();
        apply_patches_with_store(loading_request(&game, false), &backup).unwrap();
        assert_eq!(video_files(&game), shown());
    }

    #[test]
    fn a_failed_hide_keeps_the_patch_and_adds_a_note() {
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        write_loading_fixture(&game, InstallLayout::LooseBundles);
        put_video(&game, VIDEO);
        // A folder in the way makes the rename fail on every OS.
        fs::create_dir_all(game.join(HIDDEN_VIDEO).join("in-the-way")).unwrap();
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));

        let report = apply_patches_with_store(loading_request(&game, true), &backup).unwrap();

        assert_eq!(report.gears_note, Some(GEARS_STILL_SHOW));
        assert_eq!(fs::read(game.join(VIDEO)).unwrap(), VIDEO_BYTES);
        assert!(is_patched(&game));
        assert!(backup.has_backup());
    }

    #[test]
    fn a_failed_replace_leaves_the_video_shown() {
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        write_loading_fixture(&game, InstallLayout::LooseBundles);
        put_video(&game, VIDEO);
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
        apply_patches_with_store(loading_request(&game, true), &backup).unwrap();

        let err =
            apply_patches_with_store(env_request(&game, PatchId::Light), &backup).unwrap_err();

        let err = format!("{err:#}");
        assert!(err.starts_with(PATCH_REMOVED), "{err}");
        assert!(!is_patched(&game));
        assert_eq!(video_files(&game), shown());
    }

    #[test]
    fn a_stale_apply_with_no_changes_leaves_the_video_alone() {
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        write_shadow_fixture(&game, InstallLayout::LooseBundles);
        put_video(&game, HIDDEN_VIDEO);
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
        backup
            .ensure_original_bytes(
                &game,
                &[(PathBuf::from("Bundles2/_.index.bin"), b"old".to_vec())],
            )
            .unwrap();

        let err =
            apply_patches_with_store(env_request(&game, PatchId::Light), &backup).unwrap_err();

        assert!(
            format!("{err:#}").contains("produced no changes"),
            "{err:#}"
        );
        assert!(backup.has_backup());
        assert_eq!(video_files(&game), hidden());
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_bundle_write_leaves_the_video_shown() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        write_loading_fixture(&game, InstallLayout::LooseBundles);
        put_video(&game, VIDEO);
        let generated = game.join("Bundles2/TinyPoe2Smoother");
        fs::create_dir_all(&generated).unwrap();
        fs::set_permissions(&generated, fs::Permissions::from_mode(0o555)).unwrap();
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));

        let err = apply_patches_with_store(loading_request(&game, true), &backup).unwrap_err();

        assert!(format!("{err:#}").contains("failed to write"), "{err:#}");
        assert!(!is_patched(&game));
        assert_eq!(video_files(&game), shown());
    }

    #[test]
    fn a_failed_show_stops_apply_and_restore_before_any_write() {
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        let source = write_loading_fixture(&game, InstallLayout::LooseBundles);
        put_video(&game, VIDEO);
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
        apply_patches_with_store(loading_request(&game, true), &backup).unwrap();
        // A folder in the way makes the rename back fail on every OS.
        fs::create_dir_all(game.join(VIDEO).join("in-the-way")).unwrap();
        let snapshot = || (files_under(&game), fs::read(backup.path()).ok());
        let patched = snapshot();

        for err in [
            restore_backup_with_store(game.clone(), &backup).unwrap_err(),
            apply_patches_with_store(loading_request(&game, false), &backup).unwrap_err(),
        ] {
            assert!(format!("{err:#}").contains("failed to put back"), "{err:#}");
            assert!(!format!("{err:#}").contains(PATCH_REMOVED), "{err:#}");
            assert_eq!(snapshot(), patched);
        }

        let index = fs::read(&source).unwrap();
        fs::write(&source, &backup.entries().unwrap()[0].bytes).unwrap();
        let stale = snapshot();
        assert_ne!(fs::read(&source).unwrap(), index);
        for err in [
            restore_backup_with_store(game.clone(), &backup).unwrap_err(),
            apply_patches_with_store(loading_request(&game, true), &backup).unwrap_err(),
        ] {
            assert!(format!("{err:#}").contains("failed to put back"), "{err:#}");
            assert_eq!(snapshot(), stale);
        }
    }

    #[test]
    fn refusals_leave_the_loading_video_alone() {
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        write_loading_fixture(&game, InstallLayout::LooseBundles);
        put_video(&game, VIDEO);
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
        apply_patches_with_store(loading_request(&game, true), &backup).unwrap();

        let lock = backup.lock().unwrap();
        assert!(restore_backup_with_store(game.clone(), &backup).is_err());
        assert!(apply_patches_with_store(loading_request(&game, false), &backup).is_err());
        drop(lock);
        assert_eq!(video_files(&game), hidden());

        let other = fake_install(temp.path(), "other");
        put_video(&other, HIDDEN_VIDEO);
        let other_err = restore_backup_with_store(other.clone(), &backup).unwrap_err();
        assert!(
            format!("{other_err:#}").contains("another install"),
            "{other_err:#}"
        );
        let other_err =
            apply_patches_with_store(env_request(&other, PatchId::Shadow), &backup).unwrap_err();
        assert!(
            format!("{other_err:#}").contains("another install"),
            "{other_err:#}"
        );
        assert_eq!(video_files(&other), hidden());

        backup.remove().unwrap();
        let err = apply_patches_with_store(loading_request(&game, false), &backup).unwrap_err();
        assert!(
            format!("{err:#}").contains("no backup was found"),
            "{err:#}"
        );
        assert_eq!(
            restore_backup_with_store(game.clone(), &backup)
                .unwrap()
                .restored_files,
            0
        );
        assert_eq!(video_files(&game), hidden());
    }

    #[test]
    fn standalone_leaves_loose_video_files_alone() {
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        write_loading_fixture(&game, InstallLayout::ContentGgpk);
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
        for (name, files) in [(HIDDEN_VIDEO, hidden()), (VIDEO, shown())] {
            let _ = fs::remove_dir_all(game.join("Art"));
            put_video(&game, name);
            for gears in [true, false] {
                let report =
                    apply_patches_with_store(loading_request(&game, gears), &backup).unwrap();
                assert_eq!(report.changed_files, if gears { 5 } else { 1 });
                // This Content.ggpk has no Art folder.
                assert_eq!(report.gears_note, gears.then_some(GEARS_VIDEO_MISSING));
                assert!(is_patched(&game));
                assert_eq!(video_files(&game), files, "{name} gears {gears}");
            }
            restore_backup_with_store(game.clone(), &backup).unwrap();
            assert!(!is_patched(&game));
            assert_eq!(video_files(&game), files, "{name}");
        }

        put_video(&game, HIDDEN_VIDEO);
        fs::remove_file(game.join(VIDEO)).unwrap();
        backup
            .ensure_original_bytes(
                &game,
                &[(PathBuf::from("Bundles2/_.index.bin"), b"index".to_vec())],
            )
            .unwrap();
        assert!(
            restore_backup_with_store(game.clone(), &backup)
                .unwrap()
                .backup_removed
        );
        assert_eq!(video_files(&game), hidden());
    }

    const GGPK_SHOWN: [u32; 2] = [0xf3f0dc03, 0xf3f0dc03];
    const GGPK_HIDDEN: [u32; 2] = [0xf3f0dc02, 0xf3f0dc03];

    /// Adds Art like the 1.0 file. Returns where each Loading.bk2 name hash sits, main Art first.
    fn with_ggpk_videos(game: &Path) -> [u64; 2] {
        use crate::bundle::store_tests::{
            MAIN_VIDEOS, read_ggpk_file, write_test_ggpk_with_videos,
        };
        let files = ["_.index.bin", "Base.bundle.bin"]
            .map(|name| (name, read_ggpk_file(game, &format!("Bundles2/{name}"))));
        let entries = files
            .each_ref()
            .map(|(name, bytes)| (*name, bytes.as_slice()));
        write_test_ggpk_with_videos(&game.join("Content.ggpk"), &entries, &MAIN_VIDEOS, true)
            .map(Option::unwrap)
    }

    fn ggpk_video(game: &Path, slots: [u64; 2]) -> [u32; 2] {
        let content = game.join("Content.ggpk");
        slots.map(|at| crate::bundle::store_tests::name_hash_at(&content, at))
    }

    fn hide_ggpk_video(game: &Path) {
        BundleStore::new(game).hide_ggpk_loading_video().unwrap();
    }

    fn set_content_read_only(game: &Path, read_only: bool) {
        let content = game.join("Content.ggpk");
        let mut permissions = fs::metadata(&content).unwrap().permissions();
        permissions.set_readonly(read_only);
        fs::set_permissions(&content, permissions).unwrap();
    }

    #[test]
    fn standalone_gears_hide_the_video_and_restore_puts_every_byte_back() {
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        let source = write_loading_fixture(&game, InstallLayout::ContentGgpk);
        let slots = with_ggpk_videos(&game);
        let original = fs::read(&source).unwrap();
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));

        let report = apply_patches_with_store(loading_request(&game, true), &backup).unwrap();

        assert_eq!(report.changed_files, 5);
        assert_eq!(report.gears_note, None);
        assert_eq!(ggpk_video(&game, slots), GGPK_HIDDEN);
        let restored = restore_backup_with_store(game.clone(), &backup).unwrap();
        assert_eq!(restored.restored_files, 1);
        assert!(!is_patched(&game));
        assert_eq!(fs::read(&source).unwrap(), original);
    }

    #[test]
    fn standalone_apply_without_gears_shows_the_video() {
        for stale in [false, true] {
            for loading_row in [false, true] {
                let temp = tempfile::tempdir().unwrap();
                let game = temp.path().join("game");
                let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
                let request = if loading_row {
                    write_loading_fixture(&game, InstallLayout::ContentGgpk);
                    loading_request(&game, false)
                } else {
                    write_shadow_fixture(&game, InstallLayout::ContentGgpk);
                    let mut request = env_request(&game, PatchId::Shadow);
                    request
                        .params
                        .options
                        .set(PatchId::LoadingScreen, "gears", true);
                    request
                };
                let slots = with_ggpk_videos(&game);
                if stale {
                    backup
                        .ensure_original_bytes(
                            &game,
                            &[(PathBuf::from("Bundles2/_.index.bin"), b"old".to_vec())],
                        )
                        .unwrap();
                }
                hide_ggpk_video(&game);

                let report = apply_patches_with_store(request, &backup).unwrap();

                assert_eq!(report.gears_note, None);
                assert_eq!(
                    ggpk_video(&game, slots),
                    GGPK_SHOWN,
                    "stale {stale} row {loading_row}"
                );
                assert!(is_patched(&game));
            }
        }
    }

    #[test]
    fn standalone_replace_leaves_the_video_as_the_new_selection_says() {
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        let source = write_loading_fixture(&game, InstallLayout::ContentGgpk);
        let slots = with_ggpk_videos(&game);
        let original = fs::read(&source).unwrap();
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));

        for gears in [true, false, false, true, true] {
            apply_patches_with_store(loading_request(&game, gears), &backup).unwrap();
            let expected = if gears { GGPK_HIDDEN } else { GGPK_SHOWN };
            assert_eq!(ggpk_video(&game, slots), expected, "gears {gears}");
            assert!(is_patched(&game));
        }
        restore_backup_with_store(game, &backup).unwrap();
        assert_eq!(fs::read(&source).unwrap(), original);
    }

    #[test]
    fn standalone_stale_restore_shows_the_video() {
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        write_loading_fixture(&game, InstallLayout::ContentGgpk);
        let slots = with_ggpk_videos(&game);
        hide_ggpk_video(&game);
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
        backup
            .ensure_original_bytes(
                &game,
                &[(PathBuf::from("Bundles2/_.index.bin"), b"index".to_vec())],
            )
            .unwrap();

        let report = restore_backup_with_store(game.clone(), &backup).unwrap();

        assert!(report.backup_removed);
        assert_eq!(ggpk_video(&game, slots), GGPK_SHOWN);
    }

    #[test]
    fn standalone_refusals_leave_the_video_alone() {
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        write_loading_fixture(&game, InstallLayout::ContentGgpk);
        let slots = with_ggpk_videos(&game);
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
        apply_patches_with_store(loading_request(&game, true), &backup).unwrap();

        let lock = backup.lock().unwrap();
        assert!(restore_backup_with_store(game.clone(), &backup).is_err());
        assert!(apply_patches_with_store(loading_request(&game, false), &backup).is_err());
        drop(lock);
        assert_eq!(ggpk_video(&game, slots), GGPK_HIDDEN);

        let other = temp.path().join("other");
        write_loading_fixture(&other, InstallLayout::ContentGgpk);
        let other_slots = with_ggpk_videos(&other);
        hide_ggpk_video(&other);
        for err in [
            restore_backup_with_store(other.clone(), &backup).unwrap_err(),
            apply_patches_with_store(loading_request(&other, false), &backup).unwrap_err(),
        ] {
            assert!(format!("{err:#}").contains("another install"), "{err:#}");
        }
        assert_eq!(ggpk_video(&other, other_slots), GGPK_HIDDEN);

        backup.remove().unwrap();
        let err = apply_patches_with_store(loading_request(&game, false), &backup).unwrap_err();
        assert!(
            format!("{err:#}").contains("no backup was found"),
            "{err:#}"
        );
        assert_eq!(
            restore_backup_with_store(game.clone(), &backup)
                .unwrap()
                .restored_files,
            0
        );
        assert_eq!(ggpk_video(&game, slots), GGPK_HIDDEN);
    }

    #[test]
    fn standalone_failed_patch_write_leaves_the_video_shown() {
        use crate::bundle::store_tests::{before_recheck, retag_live_folders};
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        write_loading_fixture(&game, InstallLayout::ContentGgpk);
        let slots = with_ggpk_videos(&game);
        hide_ggpk_video(&game);
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));

        before_recheck(retag_live_folders);
        let err = apply_patches_with_store(loading_request(&game, true), &backup).unwrap_err();

        assert!(
            format!("{err:#}").contains("changed while patching"),
            "{err:#}"
        );
        assert!(!is_patched(&game));
        assert_eq!(ggpk_video(&game, slots), GGPK_SHOWN);
    }

    #[test]
    fn standalone_failed_hide_keeps_the_patch_and_adds_a_note() {
        use crate::bundle::store_tests::{before_recheck, main_video_neighbor, overwrite};
        for note in [GEARS_VIDEO_MISSING, GEARS_STILL_SHOW] {
            let temp = tempfile::tempdir().unwrap();
            let game = temp.path().join("game");
            write_loading_fixture(&game, InstallLayout::ContentGgpk);
            let slots = with_ggpk_videos(&game);
            let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
            if note == GEARS_VIDEO_MISSING {
                let taken = main_video_neighbor(slots[0]);
                overwrite(
                    &game.join("Content.ggpk"),
                    taken,
                    &GGPK_HIDDEN[0].to_le_bytes(),
                );
            } else {
                // The patch write keeps its open handle, so only the hide after it fails.
                before_recheck(|game| set_content_read_only(game, true));
            }

            let report = apply_patches_with_store(loading_request(&game, true), &backup).unwrap();

            set_content_read_only(&game, false);
            assert_eq!(report.gears_note, Some(note));
            assert!(is_patched(&game));
            assert!(backup.has_backup());
            assert_eq!(ggpk_video(&game, slots), GGPK_SHOWN);
        }
    }

    #[test]
    fn standalone_failed_show_stops_apply_and_restore_before_any_write() {
        for stale in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let game = temp.path().join("game");
            write_loading_fixture(&game, InstallLayout::ContentGgpk);
            let slots = with_ggpk_videos(&game);
            let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
            if stale {
                hide_ggpk_video(&game);
                backup
                    .ensure_original_bytes(
                        &game,
                        &[(PathBuf::from("Bundles2/_.index.bin"), b"index".to_vec())],
                    )
                    .unwrap();
            } else {
                apply_patches_with_store(loading_request(&game, true), &backup).unwrap();
            }
            set_content_read_only(&game, true);
            let snapshot = || (files_under(&game), fs::read(backup.path()).ok());
            let before = snapshot();

            for err in [
                restore_backup_with_store(game.clone(), &backup).unwrap_err(),
                apply_patches_with_store(loading_request(&game, stale), &backup).unwrap_err(),
            ] {
                let err = format!("{err:#}");
                assert!(err.contains("failed to put back"), "{err}");
                assert!(!err.contains(PATCH_REMOVED), "{err}");
                assert_eq!(snapshot(), before, "stale {stale}");
            }
            set_content_read_only(&game, false);
            assert_eq!(ggpk_video(&game, slots), GGPK_HIDDEN);
        }
    }

    #[test]
    fn standalone_video_show_cannot_resolve_never_blocks_restore_or_apply() {
        use crate::bundle::store_tests::overwrite;
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        write_loading_fixture(&game, InstallLayout::ContentGgpk);
        let slots = with_ggpk_videos(&game);
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
        apply_patches_with_store(loading_request(&game, true), &backup).unwrap();
        // A game update rewrote Videos without the hidden entry.
        overwrite(&game.join("Content.ggpk"), slots[0], &7u32.to_le_bytes());

        apply_patches_with_store(loading_request(&game, false), &backup).unwrap();
        assert!(is_patched(&game));
        let restored = restore_backup_with_store(game.clone(), &backup).unwrap();

        assert_eq!(restored.restored_files, 1);
        assert!(!is_patched(&game));
        assert_eq!(ggpk_video(&game, slots), [7, GGPK_SHOWN[1]]);
    }

    #[test]
    fn another_tool_blocks_apply_and_restore_until_a_repair_both_layouts() {
        use crate::bundle::store_tests::patch_test_ggpk;
        for layout in [InstallLayout::LooseBundles, InstallLayout::ContentGgpk] {
            for names in OTHER_TOOL_INDEXES {
                for with_backup in [true, false] {
                    let temp = tempfile::tempdir().unwrap();
                    let game = temp.path().join("game");
                    let (source, path, original_data) = write_shadow_fixture(&game, layout);
                    let repaired = fs::read(&source).unwrap();
                    let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
                    let changed = test_index_bytes(names);
                    match layout {
                        InstallLayout::LooseBundles => {
                            if with_backup {
                                backup
                                    .ensure_original_bytes(
                                        &game,
                                        &[(
                                            PathBuf::from("Bundles2/_.index.bin"),
                                            test_index_bytes(&[]),
                                        )],
                                    )
                                    .unwrap();
                            }
                            let generated = game.join("Bundles2/TinyPoe2Smoother");
                            fs::create_dir_all(&generated).unwrap();
                            fs::write(generated.join("0.bundle.bin"), b"ours").unwrap();
                            fs::write(&source, &changed).unwrap();
                        }
                        InstallLayout::ContentGgpk => {
                            let meta =
                                patch_test_ggpk(&game, "Folders/TinyPoe2Smoother_0", &changed);
                            if with_backup {
                                backup.ensure_ggpk_backup_meta(&game, meta).unwrap();
                            }
                        }
                    }

                    assert_other_tool_refused(&game, &backup, layout);

                    fs::write(&source, &repaired).unwrap();
                    apply_patches_with_store(env_request(&game, PatchId::Shadow), &backup).unwrap();
                    let restored = restore_backup_with_store(game.clone(), &backup).unwrap();
                    assert_eq!(restored.restored_files, 1);
                    assert!(!backup.has_backup());
                    assert_eq!(fs::read(&source).unwrap(), repaired);
                    assert!(!game.join("Bundles2/TinyPoe2Smoother").exists());
                    let mut store = BundleStore::new(&game);
                    let index = store.open_index().unwrap();
                    assert_eq!(store.read_file(&index, path).unwrap(), original_data);
                }
            }
        }
    }

    #[test]
    fn steam_restore_refuses_a_backup_index_that_is_already_patched() {
        for saved in [&["LibGGPK3/0"][..], &["TinyPoe2Smoother/0"][..]] {
            let temp = tempfile::tempdir().unwrap();
            let game = fake_install(temp.path(), "game");
            let index = game.join("Bundles2/_.index.bin");
            let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
            backup
                .ensure_original_bytes(
                    &game,
                    &[(
                        PathBuf::from("Bundles2/_.index.bin"),
                        test_index_bytes(saved),
                    )],
                )
                .unwrap();
            let live = test_index_bytes(&["TinyPoe2Smoother/0"]);
            fs::write(&index, &live).unwrap();

            for err in [
                restore_backup_with_store(game.clone(), &backup).unwrap_err(),
                apply_patches_with_store(env_request(&game, PatchId::Shadow), &backup).unwrap_err(),
            ] {
                let err = format!("{err:#}");
                assert!(err.contains("already patched"), "{saved:?} {err}");
                assert!(err.contains("Verify the game files in Steam"), "{err}");
                assert!(!err.contains(PATCH_REMOVED), "{err}");
                assert_eq!(fs::read(&index).unwrap(), live);
                assert!(backup.has_backup());
            }
        }
    }

    #[test]
    fn steam_apply_refuses_an_index_that_changed_while_preparing() {
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        write_shadow_fixture(&game, InstallLayout::LooseBundles);
        put_video(&game, HIDDEN_VIDEO);
        let index = game.join("Bundles2/_.index.bin");
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));

        BEFORE_STEAM_RECHECK.set(Some(|game| {
            let index = game.join("Bundles2/_.index.bin");
            let mut bytes = fs::read(&index).unwrap();
            bytes.push(0);
            fs::write(&index, bytes).unwrap();
        }));
        let changed_by_hook = {
            let mut bytes = fs::read(&index).unwrap();
            bytes.push(0);
            bytes
        };
        let err =
            apply_patches_with_store(env_request(&game, PatchId::Shadow), &backup).unwrap_err();

        assert!(
            format!("{err:#}").contains("changed while preparing patch"),
            "{err:#}"
        );
        assert_eq!(fs::read(&index).unwrap(), changed_by_hook);
        assert!(!backup.has_backup());
        assert!(!game.join("Bundles2/TinyPoe2Smoother").exists());
        assert_eq!(video_files(&game), hidden());
    }

    #[test]
    fn steam_restore_refuses_a_damaged_or_missing_backup_index() {
        let index_path = "Bundles2/_.index.bin";
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        let (source, _, _) = write_shadow_fixture(&game, InstallLayout::LooseBundles);
        let original = fs::read(&source).unwrap();
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
        apply_patches_with_store(env_request(&game, PatchId::Shadow), &backup).unwrap();
        put_video(&game, HIDDEN_VIDEO);
        let half = &original[..original.len() / 2];
        let short = &original[..original.len() - 1];
        let raw = decompress_bundle(&original).unwrap();
        let no_folders = pack_uncompressed_bundle(&raw[..raw.len() - 1]).unwrap();
        let saved: [&[(&str, &[u8])]; 6] = [
            &[(index_path, &no_folders)],
            &[(index_path, b"damaged")],
            &[(index_path, half)],
            &[(index_path, short)],
            &[("Bundles2/Other.bin", b"other")],
            &[],
        ];
        let mut backups = saved
            .map(|entries| {
                let entries = entries
                    .iter()
                    .map(|(path, bytes)| (PathBuf::from(path), bytes.to_vec()))
                    .collect::<Vec<_>>();
                backup.remove().unwrap();
                backup.ensure_original_bytes(&game, &entries).unwrap();
                fs::read(backup.path()).unwrap()
            })
            .to_vec();
        backups.push(b"damaged".to_vec());

        for saved in backups {
            fs::write(backup.path(), saved).unwrap();
            let snapshot = || (files_under(&game), fs::read(backup.path()).ok());
            let before = snapshot();

            for result in [
                restore_backup_with_store(game.clone(), &backup).map(drop),
                apply_patches_with_store(env_request(&game, PatchId::Shadow), &backup).map(drop),
            ] {
                let err = format!("{:#}", result.unwrap_err());
                assert!(
                    err.contains(repair_steps(InstallLayout::LooseBundles)),
                    "{err}"
                );
                assert!(!err.contains(PATCH_REMOVED), "{err}");
                assert!(snapshot() == before, "{err}");
            }
        }
    }

    type Hook = fn(&Path);

    fn start_game(_: &Path) {
        crate::install::GAME_STARTED.set(true);
    }

    fn update_steam_index(game: &Path) {
        fs::write(game.join("Bundles2/_.index.bin"), test_index_bytes(&[])).unwrap();
    }

    #[test]
    fn steam_apply_rechecks_right_before_the_index_switch() {
        let cases: [(Hook, &str, bool); 2] = [
            (
                |_| BEFORE_STEAM_RECHECK.set(Some(update_steam_index)),
                "Steam or another tool updated",
                true,
            ),
            (
                |_| BEFORE_STEAM_RECHECK.set(Some(start_game)),
                "appears to be running",
                false,
            ),
        ];
        for (hook, message, updated) in cases {
            let temp = tempfile::tempdir().unwrap();
            let game = temp.path().join("game");
            let (source, _, _) = write_shadow_fixture(&game, InstallLayout::LooseBundles);
            let original = fs::read(&source).unwrap();
            let backup = BackupStore::for_path(temp.path().join("poe2.bak"));

            BEFORE_STEAM_RECHECK.set(Some(hook));
            let err =
                apply_patches_with_store(env_request(&game, PatchId::Shadow), &backup).unwrap_err();

            let err = format!("{err:#}");
            assert!(err.contains(message), "{err}");
            assert!(err.contains("Nothing was changed"), "{err}");
            let live = if updated {
                test_index_bytes(&[])
            } else {
                original
            };
            assert_eq!(fs::read(&source).unwrap(), live);
            assert!(!backup.has_backup());
            assert!(!game.join("Bundles2/TinyPoe2Smoother").exists());
        }
    }

    #[cfg(unix)]
    #[test]
    fn steam_apply_stopped_by_the_game_keeps_the_backup_when_the_folder_stays() {
        use std::os::unix::fs::PermissionsExt;
        fn lock_folder_and_start_game(game: &Path) {
            let generated = game.join("Bundles2/TinyPoe2Smoother");
            fs::set_permissions(generated, fs::Permissions::from_mode(0o555)).unwrap();
            start_game(game);
        }
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        let (source, _, _) = write_shadow_fixture(&game, InstallLayout::LooseBundles);
        let original = fs::read(&source).unwrap();
        let generated = game.join("Bundles2/TinyPoe2Smoother");
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));

        BEFORE_STEAM_RECHECK.set(Some(|_| {
            BEFORE_STEAM_RECHECK.set(Some(lock_folder_and_start_game));
        }));
        let err =
            apply_patches_with_store(env_request(&game, PatchId::Shadow), &backup).unwrap_err();

        fs::set_permissions(&generated, fs::Permissions::from_mode(0o755)).unwrap();
        let err = format!("{err:#}");
        assert!(err.contains("appears to be running"), "{err}");
        assert!(err.contains("Restore to clean up"), "{err}");
        assert_eq!(fs::read(&source).unwrap(), original);
        assert!(backup.has_backup());
        restore_backup_with_store(game, &backup).unwrap();
        assert!(!generated.exists());
        assert!(!backup.has_backup());
        assert_eq!(fs::read(&source).unwrap(), original);
    }

    #[test]
    fn steam_restore_keeps_an_index_that_changed_while_preparing() {
        for apply in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let game = temp.path().join("game");
            let (source, _, _) = write_shadow_fixture(&game, InstallLayout::LooseBundles);
            let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
            apply_patches_with_store(env_request(&game, PatchId::Shadow), &backup).unwrap();
            put_video(&game, HIDDEN_VIDEO);
            let saved = fs::read(backup.path()).unwrap();

            BEFORE_STEAM_RECHECK.set(Some(update_steam_index));
            let result = if apply {
                apply_patches_with_store(env_request(&game, PatchId::Shadow), &backup).map(drop)
            } else {
                restore_backup_with_store(game.clone(), &backup).map(drop)
            };

            let err = format!("{:#}", result.unwrap_err());
            assert!(err.contains("Steam or another tool updated"), "{err}");
            assert!(!err.contains(PATCH_REMOVED), "{err}");
            assert_eq!(fs::read(&source).unwrap(), test_index_bytes(&[]));
            assert_eq!(fs::read(backup.path()).unwrap(), saved);
            assert_eq!(video_files(&game), hidden());
            assert!(game.join("Bundles2/TinyPoe2Smoother").exists());
            restore_backup_with_store(game.clone(), &backup).unwrap();
            assert_eq!(fs::read(&source).unwrap(), test_index_bytes(&[]));
            assert!(!backup.has_backup());
            assert!(!game.join("Bundles2/TinyPoe2Smoother").exists());
        }
    }

    #[test]
    fn a_game_start_stops_restore_before_any_write_both_layouts() {
        for layout in [InstallLayout::LooseBundles, InstallLayout::ContentGgpk] {
            let temp = tempfile::tempdir().unwrap();
            let game = temp.path().join("game");
            let source = write_loading_fixture(&game, layout);
            match layout {
                InstallLayout::LooseBundles => put_video(&game, VIDEO),
                InstallLayout::ContentGgpk => drop(with_ggpk_videos(&game)),
            }
            let original = fs::read(&source).unwrap();
            let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
            apply_patches_with_store(loading_request(&game, true), &backup).unwrap();
            let snapshot = || (files_under(&game), fs::read(backup.path()).ok());
            let before = snapshot();

            for apply in [false, true] {
                BEFORE_STEAM_RECHECK.set(Some(start_game));
                let result = if apply {
                    apply_patches_with_store(loading_request(&game, false), &backup).map(drop)
                } else {
                    restore_backup_with_store(game.clone(), &backup).map(drop)
                };

                let err = format!("{:#}", result.unwrap_err());
                assert!(err.contains("appears to be running"), "{err}");
                assert!(!err.contains(PATCH_REMOVED), "{err}");
                assert!(snapshot() == before, "{layout:?} {err}");
            }
            restore_backup_with_store(game.clone(), &backup).unwrap();
            assert!(!backup.has_backup());
            assert_eq!(fs::read(&source).unwrap(), original);
        }
    }

    #[test]
    fn standalone_apply_keeps_the_pointer_when_the_archive_grows_or_the_game_starts() {
        use crate::bundle::store_tests::{before_recheck, live_bundles2_offset, overwrite};
        const OTHER_RECORD: &[u8] = b"\x10\0\0\0FREE\0\0\0\0\0\0\0\0";
        fn append_record(game: &Path) {
            let content = game.join("Content.ggpk");
            overwrite(
                &content,
                fs::metadata(&content).unwrap().len(),
                OTHER_RECORD,
            );
        }
        let cases: [(Hook, &str, bool); 2] = [
            (append_record, "changed while patching", true),
            (start_game, "appears to be running", false),
        ];
        for (hook, message, grown) in cases {
            for apply_next in [false, true] {
                let temp = tempfile::tempdir().unwrap();
                let game = temp.path().join("game");
                let (source, _, _) = write_shadow_fixture(&game, InstallLayout::ContentGgpk);
                let original = fs::read(&source).unwrap();
                let bundles2 = live_bundles2_offset(&game);
                let backup = BackupStore::for_path(temp.path().join("poe2.bak"));

                before_recheck(hook);
                let err = apply_patches_with_store(env_request(&game, PatchId::Shadow), &backup)
                    .unwrap_err();

                let err = format!("{err:#}");
                assert!(err.contains(message), "{err}");
                assert!(err.contains("Restore to clean up"), "{err}");
                assert_eq!(live_bundles2_offset(&game), bundles2);
                assert_eq!(state_of(&game, &backup).0, PatchState::StaleBackup);
                let refused = fs::read(&source).unwrap();
                assert_eq!(refused.ends_with(OTHER_RECORD), grown);

                if apply_next {
                    apply_patches_with_store(env_request(&game, PatchId::Shadow), &backup).unwrap();
                    assert_eq!(state_of(&game, &backup).0, PatchState::Patched);
                }
                restore_backup_with_store(game.clone(), &backup).unwrap();
                assert_eq!(state_of(&game, &backup).0, PatchState::Clean);
                let expected = if grown { refused } else { original };
                assert!(fs::read(&source).unwrap() == expected, "{message}");
            }
        }
    }

    #[test]
    fn ggpk_restore_refuses_a_damaged_original_index() {
        let mut raw = 1u32.to_le_bytes().to_vec();
        raw.extend_from_slice(&3u32.to_le_bytes());
        raw.extend_from_slice(b"foo");
        let damaged = pack_uncompressed_bundle(&raw).unwrap();
        let temp = tempfile::tempdir().unwrap();
        let (game, backup, _) = patched_test_ggpk(temp.path(), &damaged);

        assert_restore_refused(&game, &backup);
    }

    #[test]
    fn ggpk_restore_needs_the_ggpk_backup_data() {
        let temp = tempfile::tempdir().unwrap();
        let (game, backup, _) = patched_test_ggpk(temp.path(), &test_index_bytes(&[]));
        backup.remove().unwrap();
        backup
            .ensure_original_bytes(
                &game,
                &[(PathBuf::from("Bundles2/_.index.bin"), test_index_bytes(&[]))],
            )
            .unwrap();

        assert_restore_refused(&game, &backup);
    }

    #[test]
    fn ggpk_restore_refuses_an_unreadable_backup() {
        let temp = tempfile::tempdir().unwrap();
        let (game, backup, _) = patched_test_ggpk(temp.path(), &test_index_bytes(&[]));
        fs::write(backup.path(), b"damaged").unwrap();

        assert_restore_refused(&game, &backup);
    }

    #[test]
    fn stale_backup_does_not_block_apply() {
        let backup_path = Path::new("/tmp/poe2.bak");

        let layout = InstallLayout::LooseBundles;
        assert!(ensure_can_apply(PatchState::Clean, backup_path, layout).is_ok());
        assert!(ensure_can_apply(PatchState::StaleBackup, backup_path, layout).is_ok());
    }

    #[test]
    fn another_tool_blocks_apply() {
        let backup_path = Path::new("/tmp/poe2.bak");

        for layout in [InstallLayout::LooseBundles, InstallLayout::ContentGgpk] {
            let err = ensure_can_apply(PatchState::ForeignEdit, backup_path, layout)
                .unwrap_err()
                .to_string();

            assert!(err.contains("another tool changed the game files"), "{err}");
            assert!(err.contains(repair_steps(layout)), "{err}");
            for name in ["tiny-poe2smoother", "LibGGPK", "PoeRedux"] {
                assert!(!err.contains(name), "{err}");
            }
        }
    }

    #[test]
    fn missing_backup_blocks_apply() {
        let backup_path = Path::new("/tmp/poe2.bak");

        let layout = InstallLayout::ContentGgpk;
        let without_backup =
            ensure_can_apply(PatchState::PatchedMissingBackup, backup_path, layout)
                .unwrap_err()
                .to_string();

        assert!(without_backup.contains("no backup was found"));
        assert!(without_backup.contains("PackCheck"));
    }

    #[test]
    fn removed_destructive_patches_are_unknown() {
        use crate::patches::parse_patch;

        for name in [
            "zero-effects",
            "remove-players",
            "remove-monsters",
            "clean-terrain",
            "zero-materials",
            "mtx-full",
        ] {
            assert_eq!(parse_patch(name), None, "{name}");
        }
    }

    fn fake_install(root: &Path, name: &str) -> PathBuf {
        let dir = root.join(name);
        fs::create_dir_all(dir.join("Bundles2")).unwrap();
        fs::write(dir.join("Bundles2/_.index.bin"), test_index_bytes(&[])).unwrap();
        dir
    }

    #[test]
    fn backup_owner_tells_installs_apart() {
        let temp = tempfile::tempdir().unwrap();
        let a = fake_install(temp.path(), "a");
        let b = fake_install(temp.path(), "b");

        assert_eq!(backup_owner(Some(&a), &a), BackupOwner::ThisInstall);
        assert_eq!(
            backup_owner(Some(&a), &b),
            BackupOwner::OtherInstall(a.clone())
        );
        assert_eq!(backup_owner(None, &b), BackupOwner::Unknown);
        let gone = temp.path().join("gone");
        assert_eq!(
            backup_owner(Some(&gone), &b),
            BackupOwner::MissingInstall(gone)
        );
        #[cfg(unix)]
        {
            let alias = temp.path().join("alias");
            std::os::unix::fs::symlink(&a, &alias).unwrap();
            assert_eq!(backup_owner(Some(&a), &alias), BackupOwner::ThisInstall);
        }
    }

    #[test]
    fn status_names_the_install_that_owns_the_backup() {
        let temp = tempfile::tempdir().unwrap();
        let a = fake_install(temp.path(), "a");
        let b = fake_install(temp.path(), "b");
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
        assert_eq!(
            install_patch_state(&backup, &b, false, false, || false),
            (PatchState::Clean, None)
        );
        assert_eq!(
            install_patch_state(&backup, &b, false, true, || false),
            (PatchState::ForeignEdit, None)
        );
        backup
            .ensure_original_bytes(
                &a,
                &[(PathBuf::from("Bundles2/_.index.bin"), b"index".to_vec())],
            )
            .unwrap();

        assert_eq!(
            install_patch_state(&backup, &a, true, false, || false),
            (PatchState::Patched, None)
        );
        assert_eq!(
            install_patch_state(&backup, &a, false, false, || false),
            (PatchState::StaleBackup, None)
        );
        assert_eq!(
            install_patch_state(&backup, &a, true, true, || false),
            (PatchState::ForeignEdit, None)
        );
        assert_eq!(
            install_patch_state(&backup, &b, false, false, || false),
            (
                PatchState::OtherInstallBackup,
                Some(fs::canonicalize(&a).unwrap())
            )
        );
        assert_eq!(
            install_patch_state(&backup, &b, false, true, || false),
            (
                PatchState::OtherInstallBackup,
                Some(fs::canonicalize(&a).unwrap())
            )
        );
        let recorded = fs::canonicalize(&a).unwrap();
        fs::remove_dir_all(&a).unwrap();
        for (ours, foreign, expected) in [
            (
                false,
                false,
                (PatchState::MissingInstallBackup, Some(recorded)),
            ),
            (true, false, (PatchState::Patched, None)),
            (false, true, (PatchState::ForeignEdit, None)),
            (true, true, (PatchState::ForeignEdit, None)),
        ] {
            assert_eq!(
                install_patch_state(&backup, &b, ours, foreign, || false),
                expected
            );
        }
        assert_eq!(
            install_patch_state(&backup, &b, true, false, || true),
            (PatchState::PatchDamaged, None)
        );
    }

    #[test]
    fn stale_restore_removes_leftover_generated_bundles() {
        let temp = tempfile::tempdir().unwrap();
        let game = fake_install(temp.path(), "game");
        let leftover = game.join("Bundles2/TinyPoe2Smoother");
        fs::create_dir_all(&leftover).unwrap();
        fs::write(leftover.join("0.bundle.bin"), b"partial").unwrap();
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
        backup
            .ensure_original_bytes(
                &game,
                &[(PathBuf::from("Bundles2/_.index.bin"), b"index".to_vec())],
            )
            .unwrap();

        let report = restore_backup_with_store(game, &backup).unwrap();
        assert!(report.backup_removed);
        assert!(!leftover.exists());
        assert!(!backup.has_backup());
    }

    #[cfg(unix)]
    #[test]
    fn backup_made_through_a_symlink_stays_owned_after_the_link_is_gone() {
        let temp = tempfile::tempdir().unwrap();
        let a = fake_install(temp.path(), "a");
        let b = fake_install(temp.path(), "b");
        let alias = temp.path().join("a-alias");
        std::os::unix::fs::symlink(&a, &alias).unwrap();
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
        backup
            .ensure_original_bytes(
                &alias,
                &[(PathBuf::from("Bundles2/_.index.bin"), b"index".to_vec())],
            )
            .unwrap();
        fs::remove_file(&alias).unwrap();

        assert_eq!(
            install_patch_state(&backup, &b, false, false, || false),
            (
                PatchState::OtherInstallBackup,
                Some(fs::canonicalize(&a).unwrap())
            )
        );
    }

    #[test]
    fn damaged_backup_header_does_not_block_apply() {
        let temp = tempfile::tempdir().unwrap();
        let game = fake_install(temp.path(), "game");
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
        fs::write(backup.path(), [0x32, 0x53]).unwrap();
        ensure_backup_is_for(&backup, &game, true, None).unwrap();
    }

    #[test]
    fn backup_from_another_install_is_kept_until_the_user_gives_it_up() {
        let temp = tempfile::tempdir().unwrap();
        let a = fake_install(temp.path(), "a");
        let b = fake_install(temp.path(), "b");
        let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
        backup
            .ensure_original_bytes(
                &a,
                &[(
                    PathBuf::from("Bundles2/_.index.bin"),
                    b"a-original".to_vec(),
                )],
            )
            .unwrap();

        let err = restore_backup_with_store(b.clone(), &backup).unwrap_err();
        assert!(
            err.to_string().contains("belongs to another install"),
            "{err}"
        );
        assert!(backup.has_backup());

        let recorded = fs::canonicalize(&a).unwrap();
        fs::remove_dir_all(&a).unwrap();
        let err = restore_backup_with_store(b.clone(), &backup).unwrap_err();
        assert!(err.to_string().contains(&display_path(&recorded)), "{err}");
        assert!(backup.has_backup());

        let report = restore_with_consent(b, &backup, Some(&recorded)).unwrap();
        assert!(report.backup_removed);
        assert!(!backup.has_backup());
    }

    struct MissingOwner {
        a: PathBuf,
        unplugged: PathBuf,
        b: PathBuf,
        backup: BackupStore,
        recorded: PathBuf,
        original: Vec<u8>,
    }

    /// `b` has the leftovers a failed Restore can leave, so a refusal that cleans up shows.
    fn missing_owner(root: &Path, layout: InstallLayout) -> MissingOwner {
        let [a, unplugged, b] = ["a", "unplugged", "b"].map(|name| root.join(name));
        let (source, _, _) = write_shadow_fixture(&a, layout);
        if layout == InstallLayout::ContentGgpk {
            with_ggpk_videos(&a);
        }
        let original = fs::read(source).unwrap();
        let backup = BackupStore::for_path(root.join("poe2.bak"));
        apply_patches_with_store(env_request(&a, PatchId::Shadow), &backup).unwrap();
        match layout {
            InstallLayout::LooseBundles => {
                write_shadow_fixture(&b, layout);
                let generated = b.join("Bundles2/TinyPoe2Smoother");
                fs::create_dir_all(&generated).unwrap();
                fs::write(generated.join("0.bundle.bin"), b"partial").unwrap();
                put_video(&b, HIDDEN_VIDEO);
            }
            InstallLayout::ContentGgpk => {
                let meta = ggpk_meta_of(&backup);
                let content = b.join("Content.ggpk");
                fs::create_dir_all(&b).unwrap();
                fs::copy(a.join("Content.ggpk"), &content).unwrap();
                crate::bundle::store_tests::overwrite(
                    &content,
                    meta.bundles2_offset_pos,
                    &meta.original_bundles2_offset.to_le_bytes(),
                );
                hide_ggpk_video(&b);
            }
        }
        let recorded = backup.recorded_game_dir().unwrap().unwrap();
        fs::rename(&a, &unplugged).unwrap();
        MissingOwner {
            a,
            unplugged,
            b,
            backup,
            recorded,
            original,
        }
    }

    #[test]
    fn dropping_the_backup_of_a_missing_install_needs_consent() {
        for (layout, apply) in [
            (InstallLayout::LooseBundles, false),
            (InstallLayout::LooseBundles, true),
            (InstallLayout::ContentGgpk, false),
            (InstallLayout::ContentGgpk, true),
        ] {
            let temp = tempfile::tempdir().unwrap();
            let MissingOwner {
                a,
                unplugged,
                b,
                backup,
                recorded,
                original,
            } = missing_owner(temp.path(), layout);
            let run = |consent: Option<&Path>| {
                if apply {
                    let request = PatchRequest {
                        forget_backup_of: consent.map(Path::to_path_buf),
                        ..env_request(&b, PatchId::Shadow)
                    };
                    apply_patches_with_store(request, &backup).map(drop)
                } else {
                    restore_with_consent(b.clone(), &backup, consent).map(drop)
                }
            };
            let snapshot = || (files_under(&b), fs::read(backup.path()).unwrap());
            let before = snapshot();
            let case = format!("{layout:?} apply {apply}");

            assert_eq!(
                state_of(&b, &backup),
                (PatchState::MissingInstallBackup, Some(recorded.clone())),
                "{case}"
            );
            for consent in [None, Some(b.as_path()), Some(unplugged.as_path())] {
                let err = format!("{:#}", run(consent).expect_err(&case));
                assert!(err.contains("missing right now"), "{case} {err}");
                assert!(err.contains(&display_path(&recorded)), "{case} {err}");
                assert!(snapshot() == before, "{case} {consent:?}");
            }

            fs::rename(&unplugged, &a).unwrap();
            let err = format!("{:#}", run(Some(&recorded)).expect_err(&case));
            assert!(err.contains("belongs to another install"), "{case} {err}");
            assert!(snapshot() == before, "{case}");
            assert_eq!(state_of(&b, &backup).0, PatchState::OtherInstallBackup);
            fs::rename(&a, &unplugged).unwrap();

            run(Some(&recorded)).unwrap();
            assert_eq!(is_patched(&b), apply, "{case}");
            assert_eq!(backup.has_backup(), apply, "{case}");
            if apply {
                assert_eq!(state_of(&b, &backup), (PatchState::Patched, None));
                restore_backup_with_store(b.clone(), &backup).unwrap();
            }
            assert!(!b.join("Bundles2/TinyPoe2Smoother").exists(), "{case}");
            match layout {
                InstallLayout::LooseBundles => assert_eq!(video_files(&b), shown(), "{case}"),
                InstallLayout::ContentGgpk => {
                    assert!(
                        fs::read(b.join("Content.ggpk")).unwrap() == original,
                        "{case}"
                    );
                }
            }
        }
    }

    fn source_of(game: &Path, layout: InstallLayout) -> PathBuf {
        game.join(match layout {
            InstallLayout::LooseBundles => "Bundles2/_.index.bin",
            InstallLayout::ContentGgpk => "Content.ggpk",
        })
    }

    #[test]
    fn an_old_consent_never_touches_a_newer_backup() {
        for layout in [InstallLayout::LooseBundles, InstallLayout::ContentGgpk] {
            let temp = tempfile::tempdir().unwrap();
            let MissingOwner {
                b,
                backup,
                recorded,
                ..
            } = missing_owner(temp.path(), layout);
            let request = PatchRequest {
                forget_backup_of: Some(recorded.clone()),
                ..env_request(&b, PatchId::Shadow)
            };
            let original = fs::read(source_of(&b, layout)).unwrap();
            apply_patches_with_store(request.clone(), &backup).unwrap();

            for state in [PatchState::Patched, PatchState::StaleBackup] {
                if state == PatchState::StaleBackup {
                    fs::write(source_of(&b, layout), &original).unwrap();
                }
                assert_eq!(state_of(&b, &backup).0, state);
                let snapshot = || (files_under(&b), fs::read(backup.path()).unwrap());
                let before = snapshot();

                for result in [
                    restore_with_consent(b.clone(), &backup, Some(&recorded)).map(drop),
                    apply_patches_with_store(request.clone(), &backup).map(drop),
                ] {
                    let err = format!("{:#}", result.unwrap_err());
                    assert!(err.contains("changed in the meantime"), "{layout:?} {err}");
                    assert!(!err.contains(PATCH_REMOVED), "{err}");
                    assert!(snapshot() == before, "{layout:?} {err}");
                }
            }
            restore_backup_with_store(b.clone(), &backup).unwrap();
            assert!(!backup.has_backup());
        }
    }

    #[test]
    fn a_game_start_stops_the_stale_cleanup_both_layouts() {
        for (layout, apply) in [
            (InstallLayout::LooseBundles, false),
            (InstallLayout::ContentGgpk, false),
            (InstallLayout::ContentGgpk, true),
        ] {
            let temp = tempfile::tempdir().unwrap();
            let game = temp.path().join("game");
            let (source, _, _) = write_shadow_fixture(&game, layout);
            let original = fs::read(&source).unwrap();
            let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
            match layout {
                InstallLayout::LooseBundles => {
                    apply_patches_with_store(env_request(&game, PatchId::Shadow), &backup).unwrap();
                    fs::write(&source, &original).unwrap();
                    put_video(&game, HIDDEN_VIDEO);
                }
                InstallLayout::ContentGgpk => {
                    crate::bundle::store_tests::before_recheck(start_game);
                    apply_patches_with_store(env_request(&game, PatchId::Shadow), &backup)
                        .unwrap_err();
                }
            }
            assert_eq!(state_of(&game, &backup).0, PatchState::StaleBackup);
            let snapshot = || (files_under(&game), fs::read(backup.path()).ok());
            let before = snapshot();

            BEFORE_STEAM_RECHECK.set(Some(start_game));
            let result = if apply {
                apply_patches_with_store(env_request(&game, PatchId::Shadow), &backup).map(drop)
            } else {
                restore_backup_with_store(game.clone(), &backup).map(drop)
            };

            let err = format!("{:#}", result.expect_err("the game is running"));
            assert!(err.contains("appears to be running"), "{err}");
            assert!(snapshot() == before, "{layout:?} apply {apply}");
            restore_backup_with_store(game.clone(), &backup).unwrap();
            assert!(!backup.has_backup());
            assert_eq!(fs::read(&source).unwrap(), original);
        }
    }

    #[test]
    fn apply_keeps_the_backup_when_its_install_comes_back_while_preparing() {
        fn plug_in(game: &Path) {
            fs::rename(game.with_file_name("unplugged"), game.with_file_name("a")).unwrap();
        }
        for layout in [InstallLayout::LooseBundles, InstallLayout::ContentGgpk] {
            let temp = tempfile::tempdir().unwrap();
            let MissingOwner {
                a,
                b,
                backup,
                recorded,
                original,
                ..
            } = missing_owner(temp.path(), layout);
            let saved = fs::read(backup.path()).unwrap();
            match layout {
                InstallLayout::LooseBundles => BEFORE_STEAM_RECHECK.set(Some(plug_in)),
                InstallLayout::ContentGgpk => crate::bundle::store_tests::before_recheck(plug_in),
            }
            let request = PatchRequest {
                forget_backup_of: Some(recorded),
                ..env_request(&b, PatchId::Shadow)
            };

            let err = apply_patches_with_store(request, &backup).unwrap_err();

            let err = format!("{err:#}");
            assert!(
                err.contains("belongs to another install"),
                "{layout:?} {err}"
            );
            assert_eq!(fs::read(backup.path()).unwrap(), saved);
            assert!(!is_patched(&b));
            restore_backup_with_store(a.clone(), &backup).unwrap();
            let source = match layout {
                InstallLayout::LooseBundles => a.join("Bundles2/_.index.bin"),
                InstallLayout::ContentGgpk => a.join("Content.ggpk"),
            };
            assert!(fs::read(source).unwrap() == original, "{layout:?}");
        }
    }

    #[test]
    fn a_patched_install_keeps_its_backup_when_its_folder_moves() {
        for layout in [InstallLayout::LooseBundles, InstallLayout::ContentGgpk] {
            for apply in [false, true] {
                let temp = tempfile::tempdir().unwrap();
                let old = temp.path().join("old");
                let game = temp.path().join("game");
                let (source, _, _) = write_shadow_fixture(&old, layout);
                let original = fs::read(&source).unwrap();
                let backup = BackupStore::for_path(temp.path().join("poe2.bak"));
                apply_patches_with_store(env_request(&old, PatchId::Shadow), &backup).unwrap();
                fs::rename(&old, &game).unwrap();
                assert_eq!(state_of(&game, &backup), (PatchState::Patched, None));

                let recorded = backup.recorded_game_dir().unwrap();
                let snapshot = || (files_under(&game), fs::read(backup.path()).unwrap());
                let before = snapshot();
                let request = PatchRequest {
                    forget_backup_of: recorded.clone(),
                    ..env_request(&game, PatchId::Shadow)
                };
                for result in [
                    restore_with_consent(game.clone(), &backup, recorded.as_deref()).map(drop),
                    apply_patches_with_store(request, &backup).map(drop),
                ] {
                    let err = format!("{:#}", result.unwrap_err());
                    assert!(err.contains("changed in the meantime"), "{layout:?} {err}");
                    assert!(snapshot() == before, "{layout:?} {err}");
                }

                if apply {
                    apply_patches_with_store(env_request(&game, PatchId::Shadow), &backup).unwrap();
                    assert!(is_patched(&game));
                    assert_eq!(
                        backup.recorded_game_dir().unwrap().unwrap(),
                        fs::canonicalize(&game).unwrap()
                    );
                }
                let restored = restore_backup_with_store(game.clone(), &backup).unwrap();
                assert_eq!(restored.restored_files, 1);
                assert!(!backup.has_backup());
                let source = game.join(source.strip_prefix(&old).unwrap());
                assert!(fs::read(source).unwrap() == original, "{layout:?}");
            }
        }
    }

    #[test]
    fn a_backup_with_no_known_owner_needs_no_consent() {
        for layout in [InstallLayout::LooseBundles, InstallLayout::ContentGgpk] {
            for (apply, damaged) in [(false, false), (true, false), (false, true), (true, true)] {
                let temp = tempfile::tempdir().unwrap();
                let MissingOwner { b, backup, .. } = missing_owner(temp.path(), layout);
                let bytes = fs::read(backup.path()).unwrap();
                let version_1 = || {
                    let manifest_len = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
                    let entries = &bytes[12 + manifest_len as usize..];
                    [&bytes[..4], &1u32.to_le_bytes(), entries].concat()
                };
                let changed = if damaged {
                    bytes[..2].to_vec()
                } else {
                    version_1()
                };
                fs::write(backup.path(), changed).unwrap();
                assert_eq!(state_of(&b, &backup), (PatchState::StaleBackup, None));

                if apply {
                    apply_patches_with_store(env_request(&b, PatchId::Shadow), &backup).unwrap();
                    assert_eq!(state_of(&b, &backup), (PatchState::Patched, None));
                } else {
                    let restored = restore_backup_with_store(b, &backup);
                    assert_eq!(restored.is_err(), damaged);
                    assert_eq!(backup.has_backup(), damaged);
                }
            }
        }
    }

    fn test_index_bytes(bundle_names: &[&str]) -> Vec<u8> {
        let mut raw = Vec::new();
        raw.extend_from_slice(&(bundle_names.len() as u32).to_le_bytes());
        for bundle_name in bundle_names {
            raw.extend_from_slice(&(bundle_name.len() as u32).to_le_bytes());
            raw.extend_from_slice(bundle_name.as_bytes());
            raw.extend_from_slice(&0u32.to_le_bytes());
        }
        raw.extend_from_slice(&0u32.to_le_bytes());
        raw.extend_from_slice(&1u32.to_le_bytes());
        raw.extend_from_slice(&0x07E47507B4A92E53u64.to_le_bytes());
        raw.extend_from_slice(&0u32.to_le_bytes());
        raw.extend_from_slice(&0u32.to_le_bytes());
        raw.extend_from_slice(&0u32.to_le_bytes());
        // open_index builds and caches paths from this even when it's empty.
        raw.extend_from_slice(&pack_uncompressed_bundle(&[]).unwrap());
        pack_uncompressed_bundle(&raw).unwrap()
    }
}
