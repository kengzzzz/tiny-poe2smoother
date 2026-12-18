use anyhow::{Context, Result, anyhow, bail};
use byteorder::{LittleEndian, ReadBytesExt, WriteBytesExt};
use std::collections::HashSet;
use std::fs;
use std::io::{Cursor, Read, Seek, Write};
use std::path::{Path, PathBuf};

const MAGIC: u32 = 0x4B425332; // "2SBK"
const VERSION: u32 = 2;
const APP_NAME: &str = env!("CARGO_PKG_NAME");
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
// v2 meta keeps the v1 name so an older app fails on the new magic and keeps the backup.
const GGPK_META_PATH: &str = "__tiny_poe2smoother/ggpk-meta-v1";
const GGPK_META_MAGIC: u32 = 0x4D475032; // "2PGM"
const GGPK_META_V2_MAGIC: u32 = 0x4D475033; // "3PGM"

#[derive(Debug, Clone)]
pub struct BackupEntry {
    pub rel_path: PathBuf,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct BackupStore {
    path: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GgpkBackupMeta {
    pub bundles2_offset_pos: u64,
    pub original_bundles2_offset: u64,
    pub appended_start: u64,
    pub appended_end: u64,
    /// `None` for the flat layout, where our bundle sits directly in Bundles2.
    pub folders: Option<GgpkFoldersMeta>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GgpkFoldersMeta {
    pub original_folders_offset: u64,
    pub original_folders_digest: [u8; 32],
    pub original_index_digest: [u8; 32],
    /// FNV-1a 64 of the data we wrote, since the copied digests can't tell our records apart.
    pub index_hash: u64,
    pub bundle_hash: u64,
}

#[derive(Debug)]
pub(crate) struct OperationLock(fs::File);

impl Drop for OperationLock {
    // A child process forked before its exec shares the handle, so closing ours keeps the lock.
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

impl BackupStore {
    pub fn from_default_location() -> Result<Self> {
        let base = dirs::data_local_dir()
            .or_else(dirs::data_dir)
            .ok_or_else(|| anyhow!("could not locate user data directory"))?;
        let dir = base.join("tiny-poe2smoother");
        Ok(Self {
            path: dir.join("poe2.bak"),
        })
    }

    #[cfg(test)]
    pub(crate) fn for_path(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn has_backup(&self) -> bool {
        self.path.exists()
    }

    /// Hold the handle until done. Never delete the lock file.
    pub(crate) fn lock(&self) -> Result<OperationLock> {
        let path = self.path.with_extension("lock");
        let open = || {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            // An elevated run can leave a read-only lock file. NFS needs a write handle to lock.
            fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(&path)
                .or_else(|err| fs::File::open(&path).map_err(|_| err))
        };
        let file = open().with_context(|| {
            format!(
                "failed to open {}.\n  Check disk space and permissions",
                path.display()
            )
        })?;
        file.try_lock().map_err(|err| match err {
            fs::TryLockError::WouldBlock => {
                anyhow!("Another Apply or Restore is running. Close the other window and retry")
            }
            fs::TryLockError::Error(err) => {
                anyhow::Error::new(err).context(format!("failed to lock {}", path.display()))
            }
        })?;
        Ok(OperationLock(file))
    }

    pub fn remove(&self) -> Result<()> {
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => {
                Err(err).with_context(|| format!("failed to remove {}", self.path.display()))
            }
        }
    }

    /// `None` for version 1 backups.
    pub fn recorded_game_dir(&self) -> Result<Option<PathBuf>> {
        let mut file = fs::File::open(&self.path)
            .with_context(|| format!("failed to read {}", self.path.display()))?;
        if file.read_u32::<LittleEndian>()? != MAGIC {
            bail!("{} is not a tiny-poe2smoother backup", self.path.display());
        }
        if file.read_u32::<LittleEndian>()? < 2 {
            return Ok(None);
        }
        let manifest_len = file.read_u32::<LittleEndian>()?;
        if u64::from(manifest_len) > file.metadata()?.len() {
            bail!("corrupt backup {}", self.path.display());
        }
        let mut manifest = vec![0; manifest_len as usize];
        file.read_exact(&mut manifest)?;
        let manifest = String::from_utf8_lossy(&manifest);
        Ok(manifest
            .split_once(" game=")
            .map(|(_, game_dir)| PathBuf::from(game_dir)))
    }

    pub fn entries(&self) -> Result<Vec<BackupEntry>> {
        if !self.path.exists() {
            return Ok(Vec::new());
        }
        read_entries(&self.path)
    }

    pub fn ensure_ggpk_backup_meta(&self, game_dir: &Path, meta: GgpkBackupMeta) -> Result<()> {
        self.ensure_original_bytes(
            game_dir,
            &[(PathBuf::from(GGPK_META_PATH), encode_ggpk_meta(meta)?)],
        )
    }

    pub fn ensure_originals(&self, game_dir: &Path, rel_paths: &[PathBuf]) -> Result<()> {
        let entries = rel_paths
            .iter()
            .map(|rel_path| {
                let abs = game_dir.join(rel_path);
                let bytes = fs::read(&abs)
                    .with_context(|| format!("failed to backup {}", abs.display()))?;
                Ok((rel_path.clone(), bytes))
            })
            .collect::<Result<Vec<_>>>()?;
        self.ensure_original_bytes(game_dir, &entries)
    }

    pub fn ensure_original_bytes(
        &self,
        game_dir: &Path,
        entries: &[(PathBuf, Vec<u8>)],
    ) -> Result<()> {
        let mut known = HashSet::new();
        if self.path.exists() {
            for entry in self.entries()? {
                known.insert(entry.rel_path);
            }
        } else {
            if let Some(parent) = self.path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut out = Vec::new();
            out.write_u32::<LittleEndian>(MAGIC)?;
            out.write_u32::<LittleEndian>(VERSION)?;
            // Canonical, so a removed symlink can't hide the owner.
            let game_dir = crate::install::normalized_game_dir(game_dir);
            let manifest = format!("{APP_NAME} v{APP_VERSION} game={}", game_dir.display());
            out.write_u32::<LittleEndian>(manifest.len() as u32)?;
            out.extend_from_slice(manifest.as_bytes());
            crate::atomic_write(&self.path, &out)?;
        }

        let mut file = fs::OpenOptions::new()
            .append(true)
            .open(&self.path)
            .with_context(|| format!("failed to open backup {}", self.path.display()))?;

        for (rel_path, bytes) in entries {
            if !known.insert(rel_path.clone()) {
                continue;
            }
            let path_bytes = rel_path.to_string_lossy().as_bytes().to_vec();
            file.write_u32::<LittleEndian>(path_bytes.len() as u32)?;
            file.write_all(&path_bytes)?;
            file.write_u64::<LittleEndian>(bytes.len() as u64)?;
            file.write_all(bytes)?;
        }
        file.flush()?;
        file.sync_all()?;
        Ok(())
    }

    /// Restores `entries` into the game dir, then deletes the backup.
    pub fn restore(
        &self,
        entries: &[BackupEntry],
        game_dir: &Path,
        remove_overlay_index: bool,
    ) -> Result<usize> {
        let mut restored = 0;
        for entry in entries {
            if is_ggpk_meta_path(&entry.rel_path) {
                continue;
            }
            restored += 1;
            let path = game_dir.join(&entry.rel_path);
            if remove_overlay_index && entry.rel_path == *"Bundles2/_.index.bin" {
                match fs::remove_file(&path) {
                    Ok(()) => {}
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                    Err(err) => {
                        return Err(err)
                            .with_context(|| format!("failed to remove {}", path.display()));
                    }
                }
                continue;
            }
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            crate::atomic_write(&path, &entry.bytes)
                .with_context(|| format!("failed to restore {}", path.display()))?;
        }
        remove_generated_bundles(game_dir)?;
        if self.path.exists() {
            fs::remove_file(&self.path)?;
        }
        Ok(restored)
    }
}

pub(crate) fn remove_generated_bundles(game_dir: &Path) -> Result<()> {
    let custom_bundle_dir = game_dir.join("Bundles2/TinyPoe2Smoother");
    match fs::remove_dir_all(&custom_bundle_dir) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err).with_context(|| {
            format!(
                "failed to remove generated bundle directory {}",
                custom_bundle_dir.display()
            )
        }),
    }
}

const LOADING_VIDEO: &str = "Art/Videos/Loading.bk2";
const HIDDEN_LOADING_VIDEO: &str = "Art/Videos/Loading.bk2.tps-off";

/// The renamed file is the only copy of the video, so no backup entry holds it.
pub(crate) fn hide_loading_video(game_dir: &Path) -> std::io::Result<()> {
    fs::rename(
        game_dir.join(LOADING_VIDEO),
        game_dir.join(HIDDEN_LOADING_VIDEO),
    )
}

pub(crate) fn show_loading_video(game_dir: &Path) -> Result<()> {
    let video = game_dir.join(LOADING_VIDEO);
    let hidden = game_dir.join(HIDDEN_LOADING_VIDEO);
    // A Steam verify or update puts the video back, which makes our copy the stale one.
    if fs::metadata(&video).is_ok_and(|meta| meta.is_file() && meta.len() > 0) {
        let _ = fs::remove_file(&hidden);
        return Ok(());
    }
    match fs::rename(&hidden, &video) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err).with_context(|| format!("failed to put back {}", video.display())),
    }
}

fn is_ggpk_meta_path(path: &Path) -> bool {
    path == Path::new(GGPK_META_PATH)
}

pub fn ggpk_backup_meta(entries: &[BackupEntry]) -> Result<Option<GgpkBackupMeta>> {
    entries
        .iter()
        .find(|entry| is_ggpk_meta_path(&entry.rel_path))
        .map(|entry| decode_ggpk_meta(&entry.bytes))
        .transpose()
}

fn encode_ggpk_meta(meta: GgpkBackupMeta) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    out.write_u32::<LittleEndian>(if meta.folders.is_some() {
        GGPK_META_V2_MAGIC
    } else {
        GGPK_META_MAGIC
    })?;
    out.write_u64::<LittleEndian>(meta.bundles2_offset_pos)?;
    out.write_u64::<LittleEndian>(meta.original_bundles2_offset)?;
    out.write_u64::<LittleEndian>(meta.appended_start)?;
    out.write_u64::<LittleEndian>(meta.appended_end)?;
    if let Some(folders) = meta.folders {
        out.write_u64::<LittleEndian>(folders.original_folders_offset)?;
        out.extend_from_slice(&folders.original_folders_digest);
        out.extend_from_slice(&folders.original_index_digest);
        out.write_u64::<LittleEndian>(folders.index_hash)?;
        out.write_u64::<LittleEndian>(folders.bundle_hash)?;
    }
    Ok(out)
}

fn decode_ggpk_meta(bytes: &[u8]) -> Result<GgpkBackupMeta> {
    let mut cursor = Cursor::new(bytes);
    let magic = cursor.read_u32::<LittleEndian>()?;
    if magic != GGPK_META_MAGIC && magic != GGPK_META_V2_MAGIC {
        bail!("backup contains invalid GGPK metadata");
    }
    let mut meta = GgpkBackupMeta {
        bundles2_offset_pos: cursor.read_u64::<LittleEndian>()?,
        original_bundles2_offset: cursor.read_u64::<LittleEndian>()?,
        appended_start: cursor.read_u64::<LittleEndian>()?,
        appended_end: cursor.read_u64::<LittleEndian>()?,
        folders: None,
    };
    if magic == GGPK_META_V2_MAGIC {
        let original_folders_offset = cursor.read_u64::<LittleEndian>()?;
        let mut original_folders_digest = [0; 32];
        cursor.read_exact(&mut original_folders_digest)?;
        let mut original_index_digest = [0; 32];
        cursor.read_exact(&mut original_index_digest)?;
        meta.folders = Some(GgpkFoldersMeta {
            original_folders_offset,
            original_folders_digest,
            original_index_digest,
            index_hash: cursor.read_u64::<LittleEndian>()?,
            bundle_hash: cursor.read_u64::<LittleEndian>()?,
        });
    }
    Ok(meta)
}

fn read_entries(path: &Path) -> Result<Vec<BackupEntry>> {
    let bytes = fs::read(path).with_context(|| format!("failed to read {}", path.display()))?;
    let mut cursor = Cursor::new(bytes.as_slice());
    if cursor.read_u32::<LittleEndian>()? != MAGIC {
        bail!("{} is not a tiny-poe2smoother backup", path.display());
    }
    let version = cursor.read_u32::<LittleEndian>()?;
    if !(1..=VERSION).contains(&version) {
        bail!("unsupported backup version {version} in {}", path.display());
    }
    if version >= 2 {
        let manifest_len = cursor.read_u32::<LittleEndian>()?;
        let remaining = (bytes.len() as u64).saturating_sub(cursor.position());
        if u64::from(manifest_len) > remaining {
            bail!(
                "corrupt backup {}: manifest length {manifest_len} exceeds {remaining} remaining bytes",
                path.display()
            );
        }
        cursor.seek(std::io::SeekFrom::Current(i64::from(manifest_len)))?;
    }
    let mut entries = Vec::new();
    // A crash mid-append can leave a truncated tail. Stop there so earlier
    // entries stay restorable.
    while cursor.position() < bytes.len() as u64 {
        let Ok(path_len) = cursor.read_u32::<LittleEndian>() else {
            break;
        };
        let Some(path_bytes) = read_chunk(&mut cursor, u64::from(path_len)) else {
            break;
        };
        let Ok(data_len) = cursor.read_u64::<LittleEndian>() else {
            break;
        };
        let Some(data) = read_chunk(&mut cursor, data_len) else {
            break;
        };
        entries.push(BackupEntry {
            rel_path: PathBuf::from(String::from_utf8(path_bytes)?),
            bytes: data,
        });
    }
    Ok(entries)
}

fn read_chunk(cursor: &mut Cursor<&[u8]>, len: u64) -> Option<Vec<u8>> {
    let remaining = (cursor.get_ref().len() as u64).saturating_sub(cursor.position());
    if len > remaining {
        return None;
    }
    let mut buf = vec![0; len as usize];
    cursor.read_exact(&mut buf).ok()?;
    Some(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operation_lock_is_shared_between_processes() {
        const CHILD_PATH: &str = "TINY_SMOOTHER_TEST_LOCK_PATH";
        const CHILD_LOCKED: &str = "TINY_SMOOTHER_TEST_EXPECT_LOCKED";
        if let Some(path) = std::env::var_os(CHILD_PATH) {
            let store = BackupStore::for_path(PathBuf::from(path));
            let expected_locked = std::env::var(CHILD_LOCKED).unwrap() == "true";
            assert_eq!(store.lock().is_err(), expected_locked);
            return;
        }
        let temp = tempfile::tempdir().unwrap();
        let store = BackupStore::for_path(temp.path().join("poe2.bak"));
        let child = |locked: bool| {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "backup::tests::operation_lock_is_shared_between_processes",
                ])
                .env(CHILD_PATH, store.path())
                .env(CHILD_LOCKED, locked.to_string())
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        };
        let lock = store.lock().unwrap();
        child(true);
        drop(lock);
        child(false);
        assert!(store.path().with_extension("lock").exists());
    }

    #[cfg(unix)]
    #[test]
    fn lock_explains_a_folder_it_cannot_create() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o555)).unwrap();
        let err = BackupStore::for_path(temp.path().join("app/poe2.bak"))
            .lock()
            .unwrap_err();
        fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(
            format!("{err:#}").contains("Check disk space and permissions"),
            "{err:#}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn lock_works_with_a_read_only_lock_file() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let store = BackupStore::for_path(temp.path().join("poe2.bak"));
        let lock_path = store.path().with_extension("lock");
        fs::write(&lock_path, b"").unwrap();
        fs::set_permissions(&lock_path, fs::Permissions::from_mode(0o444)).unwrap();

        let lock = store.lock().unwrap();
        assert!(store.lock().is_err());
        drop(lock);
    }

    #[test]
    fn backup_round_trip() {
        let temp = tempfile::tempdir().unwrap();
        let store = BackupStore {
            path: temp.path().join("poe2.bak"),
        };
        let game = temp.path().join("game");
        fs::create_dir_all(game.join("Bundles2")).unwrap();
        fs::write(game.join("Bundles2/_.index.bin"), b"index").unwrap();
        store
            .ensure_originals(&game, &[PathBuf::from("Bundles2/_.index.bin")])
            .unwrap();
        fs::create_dir_all(game.join("Bundles2/LibGGPK3")).unwrap();
        fs::write(game.join("Bundles2/LibGGPK3/0.bundle.bin"), b"custom").unwrap();
        fs::create_dir_all(game.join("Bundles2/TinyPoe2Smoother")).unwrap();
        fs::write(
            game.join("Bundles2/TinyPoe2Smoother/0.bundle.bin"),
            b"custom",
        )
        .unwrap();
        fs::write(game.join("Bundles2/_.index.bin"), b"changed").unwrap();
        let entries = store.entries().unwrap();
        assert_eq!(store.restore(&entries, &game, false).unwrap(), 1);
        assert_eq!(
            fs::read(game.join("Bundles2/_.index.bin")).unwrap(),
            b"index"
        );
        assert!(game.join("Bundles2/LibGGPK3").exists());
        assert!(!game.join("Bundles2/TinyPoe2Smoother").exists());
    }

    #[test]
    fn version_one_backup_still_parses() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("poe2.bak");
        let rel_path = b"Bundles2/_.index.bin";
        let data = b"original";
        let mut backup = Vec::new();
        backup.write_u32::<LittleEndian>(MAGIC).unwrap();
        backup.write_u32::<LittleEndian>(1).unwrap();
        backup
            .write_u32::<LittleEndian>(rel_path.len() as u32)
            .unwrap();
        backup.extend_from_slice(rel_path);
        backup.write_u64::<LittleEndian>(data.len() as u64).unwrap();
        backup.extend_from_slice(data);
        fs::write(&path, backup).unwrap();

        let entries = read_entries(&path).unwrap();

        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].rel_path, PathBuf::from("Bundles2/_.index.bin"));
        assert_eq!(entries[0].bytes, data);
        assert_eq!(
            BackupStore::for_path(path).recorded_game_dir().unwrap(),
            None
        );
    }

    #[test]
    fn recorded_game_dir_reads_the_manifest() {
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("Path of Exile 2");
        let store = BackupStore::for_path(temp.path().join("poe2.bak"));
        store
            .ensure_original_bytes(
                &game,
                &[(PathBuf::from("Bundles2/_.index.bin"), b"index".to_vec())],
            )
            .unwrap();
        assert_eq!(store.recorded_game_dir().unwrap(), Some(game));
    }

    #[test]
    fn rejects_manifest_length_beyond_remaining_bytes() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("poe2.bak");
        let mut backup = Vec::new();
        backup.write_u32::<LittleEndian>(MAGIC).unwrap();
        backup.write_u32::<LittleEndian>(VERSION).unwrap();
        backup.write_u32::<LittleEndian>(u32::MAX).unwrap();
        fs::write(&path, backup).unwrap();

        let error = read_entries(&path).unwrap_err().to_string();

        assert!(error.contains("corrupt backup"));
        assert!(error.contains(&path.display().to_string()));
    }

    #[test]
    fn ensure_original_bytes_propagates_corrupt_manifest_error() {
        let temp = tempfile::tempdir().unwrap();
        let store = BackupStore {
            path: temp.path().join("poe2.bak"),
        };
        let mut backup = Vec::new();
        backup.write_u32::<LittleEndian>(MAGIC).unwrap();
        backup.write_u32::<LittleEndian>(VERSION).unwrap();
        backup.write_u32::<LittleEndian>(u32::MAX).unwrap();
        fs::write(&store.path, &backup).unwrap();

        let error = store
            .ensure_original_bytes(
                temp.path(),
                &[(PathBuf::from("Bundles2/_.index.bin"), b"original".to_vec())],
            )
            .unwrap_err()
            .to_string();

        assert!(error.contains("corrupt backup"));
        assert!(error.contains(&store.path.display().to_string()));
        assert_eq!(fs::read(&store.path).unwrap(), backup);
    }

    #[test]
    fn truncated_trailing_entry_keeps_intact_entries_restorable() {
        let temp = tempfile::tempdir().unwrap();
        let store = BackupStore {
            path: temp.path().join("poe2.bak"),
        };
        let game = temp.path().join("game");
        store
            .ensure_original_bytes(
                &game,
                &[(PathBuf::from("Bundles2/_.index.bin"), b"original".to_vec())],
            )
            .unwrap();

        // Simulate a crash mid-append: a partial second entry at the tail.
        let mut file = fs::OpenOptions::new()
            .append(true)
            .open(&store.path)
            .unwrap();
        file.write_u32::<LittleEndian>(64).unwrap(); // path_len
        file.write_all(b"Bundles2/partial").unwrap(); // only 16 of 64 bytes
        drop(file);

        let entries = store.entries().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].rel_path, PathBuf::from("Bundles2/_.index.bin"));

        fs::create_dir_all(game.join("Bundles2")).unwrap();
        fs::write(game.join("Bundles2/_.index.bin"), b"patched").unwrap();
        assert_eq!(store.restore(&entries, &game, false).unwrap(), 1);
        assert_eq!(
            fs::read(game.join("Bundles2/_.index.bin")).unwrap(),
            b"original"
        );
    }

    #[test]
    fn absurd_data_length_is_rejected_without_allocating() {
        let temp = tempfile::tempdir().unwrap();
        let store = BackupStore {
            path: temp.path().join("poe2.bak"),
        };
        let game = temp.path().join("game");
        store
            .ensure_original_bytes(
                &game,
                &[(PathBuf::from("Bundles2/_.index.bin"), b"original".to_vec())],
            )
            .unwrap();

        // A corrupt entry claiming u64::MAX data bytes must not be trusted.
        let mut file = fs::OpenOptions::new()
            .append(true)
            .open(&store.path)
            .unwrap();
        file.write_u32::<LittleEndian>(3).unwrap();
        file.write_all(b"bad").unwrap();
        file.write_u64::<LittleEndian>(u64::MAX).unwrap();
        file.write_all(b"short").unwrap();
        drop(file);

        let entries = store.entries().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].rel_path, PathBuf::from("Bundles2/_.index.bin"));
    }

    #[test]
    fn remove_backup_ignores_missing_file() {
        let temp = tempfile::tempdir().unwrap();
        let store = BackupStore {
            path: temp.path().join("poe2.bak"),
        };

        store.remove().unwrap();
        fs::write(&store.path, b"backup").unwrap();
        store.remove().unwrap();

        assert!(!store.path.exists());
    }

    #[test]
    fn standalone_overlay_restore_removes_index_overlay() {
        let temp = tempfile::tempdir().unwrap();
        let store = BackupStore {
            path: temp.path().join("poe2.bak"),
        };
        let game = temp.path().join("game");
        fs::create_dir_all(game.join("Bundles2/TinyPoe2Smoother")).unwrap();
        store
            .ensure_original_bytes(
                &game,
                &[(PathBuf::from("Bundles2/_.index.bin"), b"original".to_vec())],
            )
            .unwrap();
        fs::write(game.join("Bundles2/_.index.bin"), b"patched").unwrap();
        fs::write(
            game.join("Bundles2/TinyPoe2Smoother/0.bundle.bin"),
            b"custom",
        )
        .unwrap();

        let entries = store.entries().unwrap();
        assert_eq!(store.restore(&entries, &game, true).unwrap(), 1);
        assert!(!game.join("Bundles2/_.index.bin").exists());
        assert!(!game.join("Bundles2/TinyPoe2Smoother").exists());
    }

    fn write_video(game: &Path, name: &str, bytes: &[u8]) {
        let dir = game.join("Art/Videos");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(name), bytes).unwrap();
    }

    fn video_files(game: &Path) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
        (
            fs::read(game.join(LOADING_VIDEO)).ok(),
            fs::read(game.join(HIDDEN_LOADING_VIDEO)).ok(),
        )
    }

    #[test]
    fn loading_video_hides_and_shows_from_every_starting_state() {
        let shown = |bytes: &[u8]| (Some(bytes.to_vec()), None);
        let hidden = |bytes: &[u8]| (None, Some(bytes.to_vec()));
        for (original, renamed, after_show, after_hide) in [
            (Some(&b"video"[..]), None, shown(b"video"), hidden(b"video")),
            (None, Some(&b"video"[..]), shown(b"video"), hidden(b"video")),
            (
                Some(&b"verified"[..]),
                Some(&b"stale"[..]),
                shown(b"verified"),
                hidden(b"verified"),
            ),
            (
                Some(&b""[..]),
                Some(&b"video"[..]),
                shown(b"video"),
                hidden(b"video"),
            ),
            (None, None, (None, None), (None, None)),
        ] {
            let temp = tempfile::tempdir().unwrap();
            let game = temp.path();
            fs::create_dir_all(game.join("Art/Videos")).unwrap();
            if let Some(bytes) = original {
                write_video(game, "Loading.bk2", bytes);
            }
            if let Some(bytes) = renamed {
                write_video(game, "Loading.bk2.tps-off", bytes);
            }
            let start = video_files(game);

            show_loading_video(game).unwrap();
            assert_eq!(video_files(game), after_show, "{start:?}");
            show_loading_video(game).unwrap();
            assert_eq!(video_files(game), after_show, "{start:?}");

            let hide = hide_loading_video(game);
            assert_eq!(video_files(game), after_hide, "{start:?}");
            if after_show.0.is_none() {
                assert_eq!(hide.unwrap_err().kind(), std::io::ErrorKind::NotFound);
            } else {
                hide.unwrap();
            }
        }
    }

    #[test]
    fn hiding_the_video_replaces_a_stale_renamed_copy() {
        let temp = tempfile::tempdir().unwrap();
        write_video(temp.path(), "Loading.bk2", b"new");
        write_video(temp.path(), "Loading.bk2.tps-off", b"old");

        hide_loading_video(temp.path()).unwrap();

        assert_eq!(video_files(temp.path()), (None, Some(b"new".to_vec())));
    }

    #[test]
    fn showing_the_video_without_its_folder_does_nothing() {
        let temp = tempfile::tempdir().unwrap();
        show_loading_video(temp.path()).unwrap();
        assert!(!temp.path().join("Art").exists());
    }

    #[test]
    fn ggpk_backup_meta_round_trips() {
        let temp = tempfile::tempdir().unwrap();
        let store = BackupStore {
            path: temp.path().join("poe2.bak"),
        };
        let game = temp.path().join("game");
        let flat = GgpkBackupMeta {
            bundles2_offset_pos: 11,
            original_bundles2_offset: 22,
            appended_start: 33,
            appended_end: 44,
            folders: None,
        };
        let in_folders = GgpkBackupMeta {
            folders: Some(GgpkFoldersMeta {
                original_folders_offset: 55,
                original_folders_digest: [6; 32],
                original_index_digest: [7; 32],
                index_hash: 88,
                bundle_hash: 99,
            }),
            ..flat
        };

        for meta in [flat, in_folders] {
            store.ensure_ggpk_backup_meta(&game, meta).unwrap();

            let entries = store.entries().unwrap();
            assert_eq!(ggpk_backup_meta(&entries).unwrap(), Some(meta));
            // The meta entry is bookkeeping, not a restored game file.
            assert_eq!(store.restore(&entries, &game, false).unwrap(), 0);
            assert!(!store.has_backup());
        }
    }

    fn decode_like_0_10(bytes: &[u8]) -> Result<[u64; 4]> {
        let mut cursor = Cursor::new(bytes);
        if cursor.read_u32::<LittleEndian>()? != 0x4D475032 {
            bail!("backup contains invalid GGPK metadata");
        }
        Ok([(); 4].map(|()| cursor.read_u64::<LittleEndian>().unwrap()))
    }

    #[test]
    fn an_older_app_cannot_read_the_folders_meta() {
        assert_eq!(GGPK_META_PATH, "__tiny_poe2smoother/ggpk-meta-v1");
        let flat = GgpkBackupMeta {
            bundles2_offset_pos: 1,
            original_bundles2_offset: 2,
            appended_start: 3,
            appended_end: 4,
            folders: None,
        };
        let in_folders = GgpkBackupMeta {
            folders: Some(GgpkFoldersMeta {
                original_folders_offset: 5,
                original_folders_digest: [6; 32],
                original_index_digest: [7; 32],
                index_hash: 8,
                bundle_hash: 9,
            }),
            ..flat
        };

        let old = encode_ggpk_meta(flat).unwrap();
        assert_eq!(decode_like_0_10(&old).unwrap(), [1, 2, 3, 4]);
        assert_eq!(decode_ggpk_meta(&old).unwrap(), flat);
        let new = encode_ggpk_meta(in_folders).unwrap();
        assert!(decode_like_0_10(&new).is_err());
        assert_eq!(decode_ggpk_meta(&new).unwrap(), in_folders);
    }
}
