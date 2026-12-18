//! Browser profile reset / restore. A profile is never deleted: it is renamed to
//! "<User Data>.SAI-backup-<timestamp>" so it can be restored later.
use crate::winops::CREATE_NO_WINDOW;
use anyhow::{bail, Result};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

const MARK: &str = ".SAI-backup-";
pub const BROWSERS: [(&str, &str, &str); 3] = [
    ("Chrome", "chrome.exe", "Google\\Chrome\\User Data"),
    ("Edge", "msedge.exe", "Microsoft\\Edge\\User Data"),
    ("Brave", "brave.exe", "BraveSoftware\\Brave-Browser\\User Data"),
];

#[derive(serde::Serialize)]
pub struct Profile {
    pub name: &'static str,
    pub process: &'static str,
    pub path: PathBuf,
    pub exists: bool,
    pub running: bool,
    pub backups: Vec<(PathBuf, i64)>,
}

pub fn is_running(process: &str) -> bool {
    let output = Command::new("tasklist.exe")
        .args(["/FI", &format!("IMAGENAME eq {process}"), "/FO", "CSV", "/NH"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    match output {
        Ok(out) => String::from_utf8_lossy(&out.stdout).to_lowercase().contains(process),
        Err(_) => true, // fail safe: assume running
    }
}

fn backups(path: &std::path::Path) -> Vec<(PathBuf, i64)> {
    let Some(parent) = path.parent() else { return Vec::new() };
    let prefix = format!("{}{MARK}", path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
    let mut list: Vec<(PathBuf, i64)> = std::fs::read_dir(parent).into_iter().flatten().flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            name.strip_prefix(&prefix).and_then(|stamp| stamp.parse::<i64>().ok()).map(|stamp| (e.path(), stamp))
        })
        .collect();
    list.sort_by_key(|b| std::cmp::Reverse(b.1));
    list
}

pub fn profiles() -> Vec<Profile> {
    let local = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default());
    BROWSERS.iter().map(|&(name, process, dir)| {
        let path = local.join(dir);
        Profile { name, process, exists: path.exists(), running: is_running(process), backups: backups(&path), path }
    }).collect()
}

pub fn reset(profile: &Profile) -> Result<String> {
    if is_running(profile.process) { bail!("Hãy đóng toàn bộ {} trước. App không tự đóng tab đang làm việc.", profile.name); }
    if !profile.path.exists() { bail!("{} chưa có profile trên máy này.", profile.name); }
    let target = PathBuf::from(format!("{}{MARK}{}", profile.path.display(), chrono::Utc::now().timestamp_millis()));
    std::fs::rename(&profile.path, &target)?;
    Ok(format!("Đã đặt lại {}. Profile cũ được giữ tại {}", profile.name, target.display()))
}

/// Restore the newest backup; the current profile (if any) is kept as another backup.
pub fn restore_latest(profile: &Profile) -> Result<String> {
    let Some((backup, _)) = profile.backups.first() else { bail!("Chưa có bản sao profile để khôi phục.") };
    if is_running(profile.process) { bail!("Hãy đóng toàn bộ {} trước khi khôi phục.", profile.name); }
    let mut note = String::new();
    if profile.path.exists() {
        let keep = PathBuf::from(format!("{}{MARK}{}", profile.path.display(), chrono::Utc::now().timestamp_millis()));
        std::fs::rename(&profile.path, &keep)?;
        note = format!(" Profile đang dùng trước đó được giữ tại {}", keep.display());
    }
    std::fs::rename(backup, &profile.path)?;
    Ok(format!("Đã khôi phục profile {}.{note}", profile.name))
}
