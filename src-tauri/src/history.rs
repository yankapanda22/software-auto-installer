//! Install history: one JSON object per line in Data/history.jsonl (append-only).
use crate::paths::within;
use anyhow::{bail, Result};
use serde_json::Value;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

fn history_path(base: &Path) -> PathBuf {
    base.join("Data").join("history.jsonl")
}

pub fn append(base: &Path, mut entry: Value) -> Result<()> {
    if let Some(object) = entry.as_object_mut() {
        object.insert("at".into(), Value::String(crate::model::now_iso()));
        object.insert("computer".into(), Value::String(std::env::var("COMPUTERNAME").unwrap_or_default()));
    }
    let path = history_path(base);
    if let Some(parent) = path.parent() { std::fs::create_dir_all(parent)?; }
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{}", serde_json::to_string(&entry)?)?;
    Ok(())
}

pub fn list(base: &Path, limit: usize) -> Vec<Value> {
    let Ok(text) = std::fs::read_to_string(history_path(base)) else { return Vec::new() };
    let mut rows: Vec<Value> = text.lines().filter(|l| !l.trim().is_empty()).filter_map(|l| serde_json::from_str(l).ok()).collect();
    rows.reverse();
    rows.truncate(limit);
    rows
}

/// Read the tail (max 512 KB) of a run log stored under Data/Workflows.
pub fn read_log(base: &Path, relative: &str) -> Result<String> {
    let root = base.join("Data").join("Workflows");
    let file = base.join(relative);
    if relative.is_empty() || !within(&root, &file) || file.extension().map(|e| e.to_ascii_lowercase()) != Some("log".into()) {
        bail!("Đường dẫn nhật ký không hợp lệ.");
    }
    let Ok(mut handle) = std::fs::File::open(&file) else { return Ok("Nhật ký không còn tồn tại.".into()) };
    let size = handle.metadata()?.len();
    let take = size.min(512 * 1024);
    handle.seek(SeekFrom::Start(size - take))?;
    let mut bytes = Vec::with_capacity(take as usize);
    handle.read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}').to_string())
}

/// Archive (not delete) the history file into Backup/.
pub fn archive(base: &Path) -> Result<()> {
    let path = history_path(base);
    if !path.exists() { return Ok(()); }
    let backup = base.join("Backup");
    std::fs::create_dir_all(&backup)?;
    std::fs::rename(path, backup.join(format!("history-{}.jsonl", chrono::Utc::now().timestamp())))?;
    Ok(())
}
