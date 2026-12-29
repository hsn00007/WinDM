//! Commands for torrents.

use std::path::PathBuf;

use tauri::State;

use crate::engine::{Shared, Task};
use crate::*;

/// Read a torrent's name and file list without starting it.
#[tauri::command]
pub async fn torrent_inspect(engine: State<'_, Shared>, src: String) -> Result<torrent::TorrentInfo, String> {
    engine.torrent_api().await?;
    // Fix 4.09 (owner, 2026-12-28): no file list in 30 seconds → the link isn't working; Add torrent says so and
    // nothing is added.
    match tokio::time::timeout(std::time::Duration::from_secs(crate::engine::torrents::FILE_LIST_WAIT_SECS), engine.torrents.inspect(&src)).await {
        Ok(r) => r,
        Err(_) => Err(crate::engine::torrents::NO_FILES_FOUND.into()),
    }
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

/// The info hash of a torrent in the list; `None` once it's gone. The panel and the download window ask every second,
/// so a torrent just deleted is asked for once more: not an error (fix 4.10: it put "Not a torrent" in the Error log).
fn hash_of(task: Option<Task>) -> Result<Option<String>, String> {
    match task {
        None => Ok(None),
        Some(t) => t.info_hash.map(Some).ok_or_else(|| "Not a torrent".to_string()),
    }
}

#[tauri::command]
pub fn torrent_files(engine: State<Shared>, id: String) -> Result<Option<Vec<torrent::TorrentFile>>, String> {
    let Some(hash) = hash_of(engine.task(&id))? else { return Ok(None) };
    engine.torrents.files(&hash).map(Some)
}

#[tauri::command]
pub async fn torrent_set_files(engine: State<'_, Shared>, id: String, files: Vec<usize>) -> Result<(), String> {
    let hash = engine.task(&id).and_then(|t| t.info_hash).ok_or("Not a torrent")?;
    engine.torrents.set_files(&hash, files).await?;
    engine.torrent_files_changed(&id).await;
    Ok(())
}

/// Copy magnet link: a magnet link for each torrent, also one added from a .torrent file or web link (fix 25).
#[tauri::command]
pub fn torrent_magnets(engine: State<Shared>, ids: Vec<String>) -> Vec<String> {
    engine.torrent_magnets(&ids)
}

#[tauri::command]
pub fn torrent_details(engine: State<Shared>, id: String) -> Result<Option<torrent::Details>, String> {
    let Some(hash) = hash_of(engine.task(&id))? else { return Ok(None) };
    engine.torrents.details(&hash).map(Some)
}

#[cfg(test)]
mod tests {
    /// 4.10: the panel asked once more for a torrent just deleted and "Not a torrent" went to the Error log.
    #[test]
    fn fix_4_10_a_deleted_torrent_is_not_an_error() {
        assert_eq!(super::hash_of(None), Ok(None));
        let task = |hash: Option<&str>| -> super::Task {
            serde_json::from_value(serde_json::json!({
                "id": "a", "kind": "torrent", "url": "x", "fileName": "x", "path": "x", "category": "torrent", "status": "paused",
                "downloaded": 0, "speed": 0.0, "error": null, "connections": 0, "addedAt": 0, "replaces": null, "infoHash": hash
            }))
            .unwrap()
        };
        assert_eq!(super::hash_of(Some(task(Some("ab")))), Ok(Some("ab".to_string())));
        // A download that isn't a torrent is still refused.
        assert_eq!(super::hash_of(Some(task(None))), Err("Not a torrent".to_string()));
    }
}
