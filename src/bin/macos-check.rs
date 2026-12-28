//! Read-only integration smoke test for the installed game (no Apply or Restore).
use anyhow::{Result, ensure};
use std::path::PathBuf;
use tiny_poe2smoother::{
    bundle::{BundleIndex, BundleStore, decompress_bundle, pack_uncompressed_bundle},
    install::{detect_install_layout, ensure_game_not_running, resolve_game_dir},
};

fn main() -> Result<()> {
    tiny_poe2smoother::init_tracing();
    let dir = resolve_game_dir(std::env::args_os().nth(1).map(PathBuf::from))?;
    println!("Game directory: {}", dir.display());
    println!("Install layout: {:?}", detect_install_layout(&dir)?);
    ensure_game_not_running(&dir)?;
    let store = BundleStore::new(&dir);
    let packed = store.read_index_bytes()?;
    let bytes = decompress_bundle(&packed)?;
    let index = BundleIndex::parse(bytes)?;
    ensure!(!index.paths().is_empty(), "the game index is empty");
    println!("Parsed {} indexed paths", index.paths().len());
    let data = b"tiny-poe2smoother macOS codec check\n".repeat(4096);
    ensure!(
        decompress_bundle(&pack_uncompressed_bundle(&data)?)? == data,
        "codec round-trip mismatch"
    );
    println!("PASS (read-only; no game files modified)");
    Ok(())
}
