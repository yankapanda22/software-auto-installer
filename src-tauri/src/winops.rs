//! Bridge to scripts/windows.ps1: JSON request file in, JSON result file out.
//! No command-string concatenation; only whitelisted operations.
use crate::paths;
use crate::store::{read_json};
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub const READ_ONLY: &[&str] = &[
    "system.status", "system.info", "system.activation.history", "system.icons.read", "system.restorepoints",
    "software.scan", "printer.list", "printer.drivers", "printer.config", "network.list",
    "security.status", "domain.check", "domain.status", "update.check",
    "driver.scan", "driver.wu.search", "file.version",
];

pub const MUTATING: &[&str] = &[
    "system.watermark", "system.hibernate", "system.pagefile", "system.icons",
    "system.restorepoint", "system.backup", "system.sysprep", "software.uninstall",
    "printer.add", "printer.remove", "printer.default", "printer.testpage", "driver.install",
    "network.map", "network.disconnect",
    "security.toggle", "security.exclude", "security.unexclude", "security.update", "security.quickscan",
    "domain.join", "domain.leave", "update.download", "update.install", "update.restart",
    "driver.wu.install", "library.replace", "update.cleanup", "font.install", "library.recycle",
];

/// Thao tác chỉ backend được gọi (sau khi tự kiểm tra SHA256 / người ký / thư mục Updates).
/// Lệnh `winop` của giao diện không được gọi thẳng: tham số thư mục do bên gọi tự đưa nên không tự bảo vệ được.
pub const INTERNAL_ONLY: &[&str] = &[
    "update.check", "update.download", "update.install", "library.replace", "update.cleanup",
    "file.version", "driver.install", "driver.wu.install", "driver.scan", "driver.wu.search", "software.scan",
    "font.install", "library.recycle",
];

static SCRIPT: OnceLock<PathBuf> = OnceLock::new();

pub fn init(script: PathBuf) {
    let _ = SCRIPT.set(script);
}

fn timeout_for(operation: &str) -> Option<Duration> {
    match operation {
        "system.backup" | "security.quickscan" | "software.uninstall" => None,
        // library.replace: chép bộ cài lớn (driver ~1 GB) lên NAS/USB có thể quá 10 phút.
        "font.install" | "driver.install" | "driver.wu.install" | "update.download" | "update.install" | "library.replace" => Some(Duration::from_secs(30 * 60)),
        "update.check" => Some(Duration::from_secs(60)),
        // Windows Update có thể mất vài phút để tìm driver.
        "driver.wu.search" => Some(Duration::from_secs(10 * 60)),
        "security.update" | "system.restorepoint" => Some(Duration::from_secs(15 * 60)),
        op if READ_ONLY.contains(&op) => Some(Duration::from_secs(120)),
        _ => Some(Duration::from_secs(10 * 60)),
    }
}

/// Run one operation. Returns `data` from the script, or the script's error message.
pub fn run(operation: &str, args: Value) -> Result<Value> { run_inner(operation, args, None) }

/// Như `run`, nhưng script được truyền `progressPath` (file JSON ghi tiến độ); Rust đọc file này ~4 lần/giây
/// và gọi `on_progress` với nội dung mới nhất (không giữ khóa nào trong lúc chờ).
pub fn run_with_progress(operation: &str, args: Value, on_progress: &dyn Fn(&Value)) -> Result<Value> { run_inner(operation, args, Some(on_progress)) }

fn run_inner(operation: &str, mut args: Value, on_progress: Option<&dyn Fn(&Value)>) -> Result<Value> {
    if !READ_ONLY.contains(&operation) && !MUTATING.contains(&operation) {
        bail!("Operation không hợp lệ: {operation}");
    }
    // Mật khẩu không ghi vào request.json trên đĩa: chuyển qua biến môi trường của tiến trình con.
    let password = args.as_object_mut().and_then(|o| o.remove("password")).and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
    let script = SCRIPT.get().ok_or_else(|| anyhow!("Chưa khởi tạo script Windows."))?;
    let dir = std::env::temp_dir().join(format!("SAI-job-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir)?;
    let request = dir.join("request.json");
    let result_path = dir.join("result.json");
    let progress_path = dir.join("progress.json");
    if on_progress.is_some() { if let Some(o) = args.as_object_mut() { o.insert("progressPath".into(), json!(progress_path)); } }
    let outcome = (|| -> Result<Value> {
        // Giữ khóa tới khi tiến trình con xong: không ai đổi được thao tác sẽ chạy bằng quyền Admin.
        let body = serde_json::to_vec(&json!({ "operation": operation, "args": args, "resultPath": result_path }))?;
        let (_request_lock, request) = paths::write_locked(&request, &body)?;
        let mut child = paths::powershell_command()
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(script)
            .arg("-RequestPath")
            .arg(&request)
            .env("SAI_PASSWORD", &password)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()?;
        // Đọc stderr song song để ống không đầy làm script treo.
        let stderr_reader = child.stderr.take().map(|mut pipe| std::thread::spawn(move || {
            use std::io::Read;
            let mut buf = Vec::new();
            let _ = pipe.by_ref().take(64 * 1024).read_to_end(&mut buf);
            let _ = std::io::copy(&mut pipe, &mut std::io::sink());
            String::from_utf8_lossy(&buf).into_owned()
        }));
        let started = Instant::now();
        let limit = timeout_for(operation);
        let mut last_poll = Instant::now() - Duration::from_secs(1);
        loop {
            if child.try_wait()?.is_some() { break; }
            if let Some(cb) = on_progress {
                if last_poll.elapsed() >= Duration::from_millis(250) {
                    last_poll = Instant::now();
                    if let Ok(Some(p)) = read_json(&progress_path) { cb(&p); }
                }
            }
            if let Some(limit) = limit {
                if started.elapsed() > limit {
                    let _ = child.kill();
                    bail!("Tác vụ Windows quá thời gian chờ ({} giây).", limit.as_secs());
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        // Thao tác ngắn có thể xong trong một nhịp poll: đọc lần cuối để không mất mẫu 100%.
        if let Some(cb) = on_progress { if let Ok(Some(p)) = read_json(&progress_path) { cb(&p); } }
        let stderr = stderr_reader.and_then(|h| h.join().ok()).unwrap_or_default();
        let result = read_json(&result_path)?.ok_or_else(|| {
            anyhow!(if stderr.trim().is_empty() { "Tiến trình Windows không trả kết quả.".to_string() } else { stderr.trim().chars().take(800).collect() })
        })?;
        if result.get("ok").and_then(Value::as_bool) != Some(true) {
            bail!("{}", result.get("error").and_then(Value::as_str).unwrap_or("Windows báo lỗi không rõ."));
        }
        Ok(result.get("data").cloned().unwrap_or(Value::Null))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    outcome
}

/// Same as `run` but normalizes the result to a list (PowerShell unrolls single-item arrays).
pub fn run_list(operation: &str, args: Value) -> Result<Vec<Value>> {
    Ok(match run(operation, args)? {
        Value::Array(items) => items.into_iter().filter(|x| x.as_object().map(|o| !o.is_empty()).unwrap_or(false)).collect(),
        Value::Null => Vec::new(),
        single => vec![single],
    })
}

/// Human message from a mutating operation result.
pub fn message(data: &Value, fallback: &str) -> String {
    match data {
        Value::String(s) => s.clone(),
        Value::Object(map) => map.get("Message").and_then(Value::as_str).unwrap_or(fallback).to_string(),
        _ => fallback.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unknown_operation_is_rejected() {
        let err = run("format.disk", json!({})).unwrap_err().to_string();
        assert!(err.contains("không hợp lệ"));
    }
    #[test]
    fn whitelists_do_not_overlap() {
        assert!(READ_ONLY.iter().all(|op| !MUTATING.contains(op)));
        assert!(INTERNAL_ONLY.iter().all(|op| READ_ONLY.contains(op) || MUTATING.contains(op)));
    }
    #[test]
    fn every_whitelisted_operation_has_a_handler() {
        let script = include_str!("../scripts/windows.ps1");
        for op in READ_ONLY.iter().chain(MUTATING) {
            assert!(script.contains(&format!("'{op}' {{")), "windows.ps1 thiếu nhánh cho {op}");
        }
    }
}
