//! Vị trí thư viện, runtime FlaUI, script PowerShell nhúng và các hàm đường dẫn an toàn.
use anyhow::{Context, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};

const WINDOWS_PS1: &str = include_str!("../scripts/windows.ps1");
const INSTALL_PS1: &str = include_str!("../scripts/install.ps1");

fn exe_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)).unwrap_or_else(|| PathBuf::from("."))
}

/// Thư mục dữ liệu riêng của app trên máy này (%LOCALAPPDATA%\NamJT\SAI-21).
pub fn local_dir() -> PathBuf {
    let root = std::env::var("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
    root.join("NamJT").join("SAI-21")
}

fn local_config_path() -> PathBuf { local_dir().join("config.json") }

pub fn has_manifest(dir: &Path) -> bool { dir.join("Data").join("manifest.json").is_file() }

fn manifest_has_items(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join("Data").join("manifest.json")).ok()
        .and_then(|t| serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')).ok())
        .map(|v| ["Apps", "Addins"].iter().any(|k| v.get(*k).and_then(Value::as_array).map(|a| !a.is_empty()).unwrap_or(false)))
        .unwrap_or(false)
}

/// Thứ tự tìm thư viện:
/// 1. biến môi trường `SAI_DATA_ROOT`;
/// 2. file `data-root.txt` cạnh EXE;
/// 3. thư mục đã chọn trong app (config.json ở LOCALAPPDATA);
/// 4. thư mục EXE hoặc tối đa 4 cấp cha có `Data\manifest.json` (ưu tiên manifest có ứng dụng);
/// 5. thư mục EXE (tạo thư viện trống).
pub fn base_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("SAI_DATA_ROOT") {
        if !custom.trim().is_empty() { return PathBuf::from(custom.trim()); }
    }
    let exe = exe_dir();
    if let Ok(text) = std::fs::read_to_string(exe.join("data-root.txt")) {
        let dir = PathBuf::from(text.trim().trim_start_matches('\u{feff}'));
        if has_manifest(&dir) { return dir; }
    }
    if let Some(dir) = configured_root() {
        if has_manifest(&dir) { return dir; }
    }
    let found: Vec<PathBuf> = exe.ancestors().take(5).filter(|d| has_manifest(d)).map(Path::to_path_buf).collect();
    found.iter().find(|d| manifest_has_items(d)).cloned().or_else(|| found.first().cloned()).unwrap_or(exe)
}

pub fn configured_root() -> Option<PathBuf> {
    let text = std::fs::read_to_string(local_config_path()).ok()?;
    let value: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    value.get("DataRoot").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).map(PathBuf::from)
}

pub fn set_configured_root(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(local_dir())?;
    let body = serde_json::json!({ "DataRoot": dir.display().to_string() });
    std::fs::write(local_config_path(), serde_json::to_vec_pretty(&body)?)?;
    Ok(())
}

/// Runtime FlaUI (Record/Replay): cạnh EXE trước, rồi trong thư mục thư viện, rồi bản 19 (rebuild\runtime).
pub fn runtime_dir(base: &Path) -> PathBuf {
    let candidates = [exe_dir().join("runtime"), base.join("runtime"), base.join("rebuild").join("runtime")];
    candidates.iter().find(|d| d.join("FlaUI.Core.dll").is_file()).cloned().unwrap_or_else(|| candidates[0].clone())
}

pub struct Scripts {
    pub windows: PathBuf,
    pub install: PathBuf,
}

/// Ghi script nhúng ra đĩa (UTF-8 có BOM để PowerShell 5.1 đọc đúng tiếng Việt).
pub fn extract_scripts() -> Result<Scripts> {
    let dir = local_dir().join("scripts");
    std::fs::create_dir_all(&dir).with_context(|| format!("Không tạo được {}", dir.display()))?;
    let write = |name: &str, body: &str| -> Result<PathBuf> {
        let path = dir.join(name);
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(body.as_bytes());
        if std::fs::read(&path).unwrap_or_default() != bytes {
            std::fs::write(&path, &bytes).with_context(|| format!("Không ghi được {}", path.display()))?;
        }
        Ok(path)
    };
    Ok(Scripts { windows: write("windows.ps1", WINDOWS_PS1)?, install: write("install.ps1", INSTALL_PS1)? })
}

pub fn powershell() -> PathBuf {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    PathBuf::from(root).join("System32\\WindowsPowerShell\\v1.0\\powershell.exe")
}

/// Lệnh Windows PowerShell 5.1 sạch: bỏ PSModulePath kế thừa (khi app được mở từ PowerShell 7, biến này trỏ tới
/// module của pwsh 7 khiến 5.1 không nạp được Get-AuthenticodeSignature, Get-FileHash...).
pub fn powershell_command() -> std::process::Command {
    let mut command = std::process::Command::new(powershell());
    command.env_remove("PSModulePath");
    command
}

/// `candidate` là `root` hoặc nằm bên trong `root`.
pub fn within(root: &Path, candidate: &Path) -> bool {
    let root = normalize(root);
    let candidate = normalize(candidate);
    let prefix = format!("{}\\", root.trim_end_matches('\\'));
    candidate == root || candidate.starts_with(prefix.as_str())
}

/// Đường dẫn tuyệt đối, chữ thường, bỏ `.`/`..` (không đụng tới đĩa).
pub fn normalize(path: &Path) -> String {
    let absolute = if path.is_absolute() { path.to_path_buf() } else { std::env::current_dir().unwrap_or_default().join(path) };
    let text = absolute.to_string_lossy().replace('/', "\\");
    let mut parts: Vec<String> = Vec::new();
    for part in text.split('\\') {
        match part {
            "" | "." => {}
            ".." => { if parts.len() > 1 { parts.pop(); } }
            other => parts.push(other.to_string()),
        }
    }
    let joined = parts.join("\\");
    if text.starts_with("\\\\") { format!("\\\\{joined}").to_lowercase() } else { joined.to_lowercase() }
}

/// Tên thư mục/file an toàn (không ký tự cấm, không tên thiết bị dành riêng).
pub fn segment(value: &str) -> String {
    let mut text: String = value.chars().map(|c| if "<>:\"/\\|?*".contains(c) || (c as u32) < 32 { '_' } else { c }).collect();
    while text.ends_with('.') || text.ends_with(' ') { text.pop(); }
    let text: String = text.trim().chars().take(100).collect();
    let lower = text.to_lowercase();
    let stem = lower.split('.').next().unwrap_or("");
    let reserved = ["con", "prn", "aux", "nul"].contains(&stem)
        || ((stem.starts_with("com") || stem.starts_with("lpt")) && stem.len() == 4 && stem[3..].chars().all(|c| c.is_ascii_digit()));
    if text.is_empty() { "General".into() } else if reserved { format!("_{text}") } else { text }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn within_works() {
        assert!(within(Path::new("C:\\A\\B"), Path::new("C:\\a\\b\\c.txt")));
        assert!(!within(Path::new("C:\\A\\B"), Path::new("C:\\A\\BC\\x")));
        assert!(!within(Path::new("C:\\A\\B"), Path::new("C:\\A\\B\\..\\C")));
    }
    #[test]
    fn segment_works() {
        assert_eq!(segment("con"), "_con");
        assert_eq!(segment("a/b. "), "a_b");
        assert_eq!(segment(""), "General");
    }
}
