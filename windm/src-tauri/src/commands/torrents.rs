//! Commands for torrents.

use std::path::PathBuf;

use tauri::State;

use crate::engine::{Shared, Task};
use crate::*;

/// Read a torrent's name and file list without starting it.
#[tauri::command]
pub async fn torrent_inspect(engine: State<'_, Shared>, src: String) -> Result<torrent::TorrentInfo, String> {
    engine.torrent_api().await?;
    engine.torrents.inspect(&src).await
}

#[tauri::command]
pub async fn add_torrent(
    engine: State<'_, Shared>,
    src: String,
    name: Option<String>,
    only_files: Option<Vec<usize>>,
    directory: Option<String>,
    start: bool,
) -> Result<Task, String> {
    let directory = directory.filter(|d| !d.trim().is_empty()).map(PathBuf::from);
    engine.add_torrent(src, name, only_files, directory, start).await
}

#[tauri::command]
pub fn torrent_files(engine: State<Shared>, id: String) -> Result<Vec<torrent::TorrentFile>, String> {
    let hash = engine.task(&id).and_then(|t| t.info_hash).ok_or("Not a torrent")?;
    engine.torrents.files(&hash)
}

#[tauri::command]
pub async fn torrent_set_files(engine: State<'_, Shared>, id: String, files: Vec<usize>) -> Result<(), String> {
    let hash = engine.task(&id).and_then(|t| t.info_hash).ok_or("Not a torrent")?;
    engine.torrents.set_files(&hash, files).await
}

#[tauri::command]
pub fn torrent_details(engine: State<Shared>, id: String) -> Result<torrent::Details, String> {
    let hash = engine.task(&id).and_then(|t| t.info_hash).ok_or("Not a torrent")?;
    engine.torrents.details(&hash)
}
