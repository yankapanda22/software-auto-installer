//! Install queue: items are installed one after another with scripts/install.ps1
//! (or PnPUtil for INF/folder drivers). Results go to the manifest and history.
use crate::catalog::driver_target;
use crate::model::{is_font_source, mode_of, name_of, workflow_of, wf_text};
use crate::paths::{self, segment};
use crate::store::{atomic_write, read_json, text, Store};
use crate::winops::{self, CREATE_NO_WINDOW};
use anyhow::{bail, Result};
use serde_json::{json, Value};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub enum Status { Pending, Running, Done, Failed, Cancelled, Skipped }

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueItem {
    pub id: String,
    pub name: String,
    pub status: Status,
    pub message: String,
    pub stage: String,
    pub percent: f32,
    pub reboot: bool,
    #[serde(skip)]
    pub license_key: String,
}

#[derive(Default, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Queue {
    pub items: Vec<QueueItem>,
    pub running: bool,
    pub stop_on_error: bool,
}

pub struct Options {
    pub stop_on_error: bool,
    pub create_shortcut: bool,
    pub launch_after_install: bool,
}

struct Outcome { ok: bool, cancelled: bool, message: String, reboot: bool, exit_code: Value, log: String }

const INSTALLABLE: &[&str] = &["exe", "msi", "msix", "appx", "msixbundle", "appxbundle", "zip"];

/// ZIP portable → (thư mục cài, file mở app, tên shortcut). Mặc định giải nén vào %ProgramFiles%\\<tên thư mục app>
/// (PortableFolderName của bản 19, nếu không có thì tên mục) và tạo shortcut ra Desktop (ShortcutName, nếu không có thì tên mục).
/// File mở app: PortableExeRelativePath nếu có; không có thì install.ps1 tự tìm EXE chính sau khi giải nén.
/// Mục đã đặt InstallDirectory riêng thì giữ nguyên. Tên lấy từ manifest đều được làm sạch.
fn portable_defaults(item: &Value, is_zip: bool) -> (String, String, String) {
    let explicit = text(item, "InstallDirectory");
    if !is_zip { return (explicit, String::new(), String::new()); }
    let clean = |v: String| if v.trim().is_empty() { String::new() } else { segment(&v) };
    let folder = { let f = clean(text(item, "PortableFolderName")); if f.is_empty() { clean(name_of(item)) } else { f } };
    let install_dir = if !explicit.trim().is_empty() { explicit } else if folder.is_empty() { String::new() } else { format!("%ProgramFiles%\\{folder}") };
    let rel = text(item, "PortableExeRelativePath").replace('/', "\\");
    let rel_ok = !rel.is_empty() && !rel.contains(':') && !rel.starts_with('\\') && rel.split('\\').all(|p| !p.is_empty() && p != "." && p != "..");
    let launch = if rel_ok && !install_dir.is_empty() { format!("{{InstallDir}}\\{rel}") } else { String::new() };
    let shortcut = if install_dir.is_empty() { String::new() } else { let n = clean(text(item, "ShortcutName")); if n.is_empty() { clean(name_of(item)) } else { n } };
    (install_dir, launch, shortcut)
}

/// Thay %BIẾN% bằng biến môi trường (như ExpandEnvironmentVariables của Windows).
fn expand_env(value: &str) -> String {
    let mut out = String::new();
    let mut rest = value;
    while let Some(start) = rest.find('%') {
        let Some(len) = rest[start + 1..].find('%') else { break };
        let name = &rest[start + 1..start + 1 + len];
        match std::env::var(name) {
            Ok(v) if !name.is_empty() => { out.push_str(&rest[..start]); out.push_str(&v); }
            _ => out.push_str(&rest[..start + len + 2]),
        }
        rest = &rest[start + len + 2..];
    }
    out.push_str(rest);
    out
}

/// EXE chính trong thư mục portable (cùng quy tắc ưu tiên với install.ps1, chỉ xét thư mục gốc).
fn portable_exe(dir: &Path, launch: &str, names: &[String]) -> Option<PathBuf> {
    if !launch.is_empty() {
        let p = PathBuf::from(launch.replace("{InstallDir}", &dir.display().to_string()));
        return p.is_file().then_some(p);
    }
    let skip = ["unins", "uninstall", "setup", "install", "update", "crash", "helper", "redist"];
    let exes: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path())
        .filter(|p| p.extension().map(|x| x.eq_ignore_ascii_case("exe")).unwrap_or(false))
        .filter(|p| { let n = p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default(); !skip.iter().any(|k| n.contains(k)) })
        .collect();
    let words: Vec<String> = names.iter().flat_map(|n| n.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() >= 3).map(String::from).collect::<Vec<_>>()).collect();
    exes.iter().find(|p| { let n = p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default(); words.iter().any(|w| n.contains(w.as_str())) })
        .or(if exes.len() == 1 { exes.first() } else { None }).cloned()
}

/// App ZIP portable trong thư viện đã giải nén ra máy (Windows không ghi chúng vào Registry): trả danh sách để
/// coi như "đã cài". Phiên bản đọc từ chính file EXE (không đọc được thì để trống = "Đã cài").
pub fn portable_installed(store: &Store, registry: &[crate::catalog::Program]) -> Vec<crate::catalog::Program> {
    let known: Vec<String> = registry.iter().map(|p| crate::catalog::normalize_name(&p.name)).collect();
    let mut found: Vec<(String, PathBuf, PathBuf)> = Vec::new();
    for item in store.all_items() {
        let Ok(source) = store.resolve_entry(&item) else { continue };
        if !source.extension().map(|x| x.eq_ignore_ascii_case("zip")).unwrap_or(false) { continue; }
        let name = name_of(&item);
        if name.trim().is_empty() || known.contains(&crate::catalog::normalize_name(&name)) { continue; }
        let (dir, launch, shortcut) = portable_defaults(&item, true);
        if dir.is_empty() { continue; }
        let dir = PathBuf::from(expand_env(&dir));
        if !dir.is_dir() { continue; }
        if let Some(exe) = portable_exe(&dir, &launch, &[name.clone(), shortcut]) { found.push((name, dir, exe)); }
    }
    if found.is_empty() { return Vec::new(); }
    let versions = crate::catalog::file_versions(&found.iter().map(|(_, _, e)| e.clone()).collect::<Vec<_>>());
    found.iter().map(|(name, dir, exe)| {
        let version = versions.get(&paths::normalize(exe)).cloned().unwrap_or_default();
        crate::catalog::Program::portable(name, &version, &dir.display().to_string())
    }).collect()
}

/// Build the JSON config consumed by install.ps1 (same fields as v19/v20).
pub fn make_config(store: &Store, item: &Value, runtime: &Path, folder: &Path, options: &Options) -> Result<Value> {
    let workflow = workflow_of(item);
    let auto = mode_of(item) == "Auto";
    let source = store.resolve_entry(item)?;
    let ext = source.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if !INSTALLABLE.contains(&ext.as_str()) { bail!("Chọn EXE/MSI/MSIX/APPX hoặc ZIP portable để cài. Mục thư mục dùng để lưu trữ."); }
    let steps = item.get("AutomationSteps").or_else(|| workflow.get("AutomationSteps")).cloned().unwrap_or(json!([]));
    let after = item.get("AfterLaunchSteps").or_else(|| workflow.get("AfterLaunchSteps")).cloned().unwrap_or(json!([]));
    let args = { let a = wf_text(&workflow, "InstallerArguments"); if a.is_empty() { text(item, "InstallerArguments") } else { a } };
    let has_steps = steps.as_array().map(|a| !a.is_empty()).unwrap_or(false);
    if auto && !has_steps && args.trim().is_empty() && !matches!(ext.as_str(), "zip" | "msix" | "appx" | "msixbundle" | "appxbundle") {
        bail!("Auto cần bản ghi hoặc tham số silent. Không tự đoán nút của bộ cài.");
    }
    let key_source = { let k = wf_text(&workflow, "KeySource"); if k.is_empty() { "Prompt".to_string() } else { k } };
    let resolve = |value: &str, base: &str| -> String {
        if value.is_empty() { return String::new(); }
        store.resolve_resource(value, if base.is_empty() { "SetupRoot" } else { base }).display().to_string()
    };
    let mut actions = Vec::new();
    if auto {
        for action in item.get("PostInstallActions").and_then(Value::as_array).cloned().unwrap_or_default() {
            let mut next = action.clone();
            let src = { let s = text(&action, "SourcePath"); if s.is_empty() { text(&action, "SourceRelativePath") } else { s } };
            if !src.is_empty() { next["SourcePath"] = json!(resolve(&src, &text(&action, "SourceBase"))); }
            let target = text(&action, "Target");
            if text(&action, "Mode") == "Run" && !target.is_empty() && !target.contains('{') {
                next["Target"] = json!(resolve(&target, &text(&action, "TargetBase")));
            }
            actions.push(next);
        }
    }
    // ZIP portable thêm từ bản 19: có PortableFolderName / PortableExeRelativePath / ShortcutName thay cho quy trình.
    let (install_dir, portable_launch, portable_shortcut) = portable_defaults(item, ext == "zip");
    let launch = { let l = wf_text(&workflow, "LaunchPath"); if l.is_empty() { text(item, "LaunchPath") } else { l } };
    let launch = if launch.is_empty() { portable_launch } else { launch };
    let timeout = workflow.get("TimeoutSeconds").and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))).unwrap_or(7200).clamp(30, 86400);
    let gen_base = wf_text(&workflow, "GeneratorSourceBase");
    let config = json!({
        "Mode": if auto { "Auto" } else { "Manual" },
        "LaunchFile": source.display().to_string(),
        "WorkingDirectory": source.parent().map(|p| p.display().to_string()).unwrap_or_default(),
        "LaunchArguments": args,
        "InstallDirectory": install_dir,
        "AppName": name_of(item),
        "Base": store.base.display().to_string(),
        "ResultPath": folder.join("result.json"), "StopPath": folder.join("stop"), "CancelPath": folder.join("cancel"),
        "LogPath": folder.join("run.log"), "ProgressPath": folder.join("progress.json"),
        "Runtime": runtime.display().to_string(),
        "CreateShortcut": options.create_shortcut || !portable_shortcut.is_empty(),
        "ShortcutName": portable_shortcut, "LaunchAfterInstall": options.launch_after_install,
        "TimeoutSeconds": timeout,
        "AutomationSteps": if auto { steps } else { json!([]) },
        "AfterLaunchSteps": if auto { after } else { json!([]) },
        "PostInstallActions": actions,
        "KeySource": if auto { key_source } else { "None".into() },
        "KeyText": "", // khóa Text không ghi ra config.json; truyền qua biến môi trường (xem run_script)
        "GeneratorPath": resolve(&wf_text(&workflow, "GeneratorPath"), &gen_base),
        "GeneratorOutputFile": resolve(&wf_text(&workflow, "GeneratorOutputFile"), &gen_base),
        "GeneratorArguments": wf_text(&workflow, "GeneratorArguments"),
        "GeneratorStage": wf_text(&workflow, "GeneratorStage"),
        "LaunchPath": launch,
        "LaunchArgumentsAfterInstall": wf_text(&workflow, "LaunchArgumentsAfterInstall"),
        "StripSingleRoot": item.get("StripSingleRoot").and_then(Value::as_bool).unwrap_or(false)
    });
    std::fs::create_dir_all(folder)?;
    atomic_write(&folder.join("config.json"), &config)?;
    Ok(config)
}

#[allow(clippy::too_many_arguments)]
fn run_script(store: &Arc<Mutex<Store>>, item: &Value, script: &Path, runtime: &Path, options: &Options, key: &str,
              cancel: &AtomicBool, progress: &dyn Fn(f32, String)) -> Outcome {
    let base = store.lock().unwrap_or_else(|e| e.into_inner()).base.clone();
    let folder = base.join("Data").join("Workflows").join(segment(&text(item, "Id"))).join("runs").join(chrono::Local::now().format("%Y-%m-%d-%H%M%S").to_string());
    let config = { let s = store.lock().unwrap_or_else(|e| e.into_inner()); make_config(&s, item, runtime, &folder, options) };
    let config = match config { Ok(c) => c, Err(e) => return Outcome { ok: false, cancelled: false, message: e.to_string(), reboot: false, exit_code: Value::Null, log: String::new() } };
    let log = folder.join("run.log").strip_prefix(&base).map(|p| p.display().to_string()).unwrap_or_default();
    let mut key = key.to_string();
    if text(&config, "KeySource") == "Text" {
        match crate::secret::unprotect(&wf_text(&workflow_of(item), "KeyText")) {
            Ok(k) => key = k,
            Err(e) => return Outcome { ok: false, cancelled: false, message: e.to_string(), reboot: false, exit_code: Value::Null, log },
        }
    }
    // Khóa config.json suốt lúc cài: script chạy quyền Admin không đọc phải bản bị sửa.
    let (_config_lock, config_path) = match serde_json::to_vec_pretty(&config).map_err(anyhow::Error::from)
        .and_then(|body| paths::write_locked(&folder.join("config.json"), &body)) {
        Ok(locked) => locked,
        Err(e) => return Outcome { ok: false, cancelled: false, message: e.to_string(), reboot: false, exit_code: Value::Null, log },
    };
    let spawned = paths::powershell_command()
        .args(["-NoProfile", "-STA", "-ExecutionPolicy", "Bypass", "-File"]).arg(script)
        .arg("-ConfigPath").arg(&config_path)
        .env("SAI_LICENSE_KEY", key)
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    let mut child = match spawned { Ok(c) => c, Err(e) => return Outcome { ok: false, cancelled: false, message: e.to_string(), reboot: false, exit_code: Value::Null, log } };
    let progress_path = PathBuf::from(text(&config, "ProgressPath"));
    let cancel_path = PathBuf::from(text(&config, "CancelPath"));
    let mut cancel_sent = false;
    let mut last_poll = Instant::now() - Duration::from_secs(1);
    let code = loop {
        if let Ok(Some(status)) = child.try_wait() { break status.code(); }
        if cancel.load(Ordering::Relaxed) && !cancel_sent {
            let _ = std::fs::write(&cancel_path, "cancel"); // installer itself is never killed
            cancel_sent = true;
        }
        if last_poll.elapsed() >= Duration::from_millis(500) {
            last_poll = Instant::now();
            if let Ok(Some(p)) = read_json(&progress_path) {
                let percent = p.get("percent").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                let stage = if percent >= 100.0 { "Đang lưu kết quả".into() } else { text(&p, "stage") };
                progress(percent.clamp(0.0, 99.0), stage);
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let result = read_json(&PathBuf::from(text(&config, "ResultPath"))).ok().flatten().unwrap_or(Value::Null);
    let ok = code == Some(0) && result.get("ok").and_then(Value::as_bool) == Some(true);
    let message = if ok { text(&result, "message") } else {
        let e = text(&result, "error");
        if e.is_empty() { format!("Quy trình dừng với mã {}", code.map(|c| c.to_string()).unwrap_or_else(|| "?".into())) } else { e }
    };
    Outcome {
        ok, cancelled: !ok && message.starts_with("Đã hủy"), reboot: result.get("rebootRequired").and_then(Value::as_bool).unwrap_or(false),
        exit_code: result.get("exitCode").cloned().unwrap_or(Value::Null), message, log,
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

/// Chạy hàng đợi; nếu có panic thì đánh dấu mục đang chạy là lỗi và luôn tắt cờ `running` để giao diện không kẹt.
pub fn run_queue(store: Arc<Mutex<Store>>, queue: Arc<Mutex<Queue>>, script: PathBuf, runtime: PathBuf, options: Options,
                 cancel: Arc<AtomicBool>, notify: Arc<dyn Fn() + Send + Sync>) {
    let (q2, n2) = (queue.clone(), notify.clone());
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || run_queue_inner(store, queue, script, runtime, options, cancel, notify)));
    if result.is_err() {
        let mut q = lock(&q2);
        for item in q.items.iter_mut() {
            match item.status {
                Status::Running => { item.status = Status::Failed; item.message = "Lỗi nội bộ không mong đợi; xem lịch sử.".into(); item.stage.clear(); }
                Status::Pending => { item.status = Status::Skipped; item.message = "Bỏ qua do lỗi nội bộ.".into(); }
                _ => {}
            }
        }
        q.running = false;
        drop(q);
        n2();
    }
}

/// Run the queue on the current (background) thread. `notify` is called whenever the queue changes.
fn run_queue_inner(store: Arc<Mutex<Store>>, queue: Arc<Mutex<Queue>>, script: PathBuf, runtime: PathBuf, options: Options,
                 cancel: Arc<AtomicBool>, notify: Arc<dyn Fn() + Send + Sync>) {
    let count = queue.lock().unwrap_or_else(|e| e.into_inner()).items.len();
    for index in 0..count {
        let (id, key) = {
            let mut q = queue.lock().unwrap_or_else(|e| e.into_inner());
            let entry = &mut q.items[index];
            if cancel.load(Ordering::Relaxed) {
                entry.status = Status::Skipped;
                entry.message = "Bỏ qua do đã dừng hàng đợi.".into();
                continue;
            }
            entry.status = Status::Running;
            entry.stage = "Đang bắt đầu".into();
            (entry.id.clone(), std::mem::take(&mut entry.license_key)) // key is never kept after use
        };
        notify();
        let item = store.lock().unwrap_or_else(|e| e.into_inner()).find(&id);
        let started = Instant::now();
        let outcome = match item.clone() {
            None => Outcome { ok: false, cancelled: false, message: "Mục không còn trong thư viện.".into(), reboot: false, exit_code: Value::Null, log: String::new() },
            Some(item) => {
                let driver = { let s = store.lock().unwrap_or_else(|e| e.into_inner()); driver_target(&s, &item) };
                let font = store.lock().unwrap_or_else(|e| e.into_inner()).resolve_entry(&item).ok().filter(|p| is_font_source(p));
                if let Some(path) = font {
                    { queue.lock().unwrap_or_else(|e| e.into_inner()).items[index].stage = "Đang cài font".into(); }
                    notify();
                    match winops::run("font.install", json!({ "path": path })) {
                        Ok(data) => Outcome { ok: true, cancelled: false, message: winops::message(&data, "Đã cài font."), reboot: false, exit_code: Value::Null, log: String::new() },
                        Err(e) => Outcome { ok: false, cancelled: false, message: e.to_string(), reboot: false, exit_code: Value::Null, log: String::new() },
                    }
                } else if let Some(path) = driver {
                    { queue.lock().unwrap_or_else(|e| e.into_inner()).items[index].stage = "Đang cài driver bằng PnPUtil".into(); }
                    notify();
                    match winops::run("driver.install", json!({ "path": path })) {
                        Ok(data) => Outcome { ok: true, cancelled: false, message: winops::message(&data, "Đã cài driver."), reboot: data.get("RebootRequired").and_then(Value::as_bool).unwrap_or(false), exit_code: data.get("ExitCode").cloned().unwrap_or(Value::Null), log: String::new() },
                        Err(e) => Outcome { ok: false, cancelled: false, message: e.to_string(), reboot: false, exit_code: Value::Null, log: String::new() },
                    }
                } else {
                    let queue_ref = queue.clone();
                    let notify_ref = notify.clone();
                    let last = Mutex::new(Instant::now());
                    run_script(&store, &item, &script, &runtime, &options, &key, &cancel, &move |percent: f32, stage: String| {
                        { let mut q = queue_ref.lock().unwrap_or_else(|e| e.into_inner()); q.items[index].percent = percent; q.items[index].stage = stage; }
                        let mut last = last.lock().unwrap_or_else(|e| e.into_inner());
                        if last.elapsed() > Duration::from_millis(250) { *last = Instant::now(); notify_ref(); }
                    })
                }
            }
        };
        // Persist result: manifest LastInstall + history line.
        if let Some(item) = item {
            let mut s = store.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(entry) = s.find_mut(&id) {
                entry["LastInstall"] = json!({ "ok": outcome.ok, "at": crate::model::now_iso(), "message": outcome.message, "rebootRequired": outcome.reboot, "cancelled": outcome.cancelled });
            }
            let _ = s.save_manifest();
            let _ = crate::history::append(&s.base, json!({
                "id": id, "name": name_of(&item), "mode": mode_of(&item), "ok": outcome.ok, "cancelled": outcome.cancelled,
                "message": outcome.message, "rebootRequired": outcome.reboot, "exitCode": outcome.exit_code,
                "durationMs": started.elapsed().as_millis() as u64, "logPath": outcome.log
            }));
        }
        let stop = {
            let mut q = queue.lock().unwrap_or_else(|e| e.into_inner());
            let entry = &mut q.items[index];
            entry.status = if outcome.ok { Status::Done } else if outcome.cancelled { Status::Cancelled } else { Status::Failed };
            if outcome.ok { entry.percent = 100.0; }
            entry.stage.clear();
            entry.message = outcome.message;
            entry.reboot = outcome.reboot;
            !outcome.ok && q.stop_on_error
        };
        if stop { cancel.store(true, Ordering::Relaxed); }
        notify();
    }
    queue.lock().unwrap_or_else(|e| e.into_inner()).running = false;
    notify();
}

#[cfg(test)]
mod portable_tests {
    use super::*;

    #[test]
    fn v19_portable_zip_gets_folder_launch_and_shortcut() {
        let item = json!({ "Kind": "PORTABLE_ZIP", "PortableFolderName": "WinBox Windows", "PortableExeRelativePath": "WinBox.exe", "ShortcutName": "WinBox" });
        assert_eq!(portable_defaults(&item, true), ("%ProgramFiles%\\WinBox Windows".into(), "{InstallDir}\\WinBox.exe".into(), "WinBox".into()));
        assert!(crate::model::installable(&item, crate::model::Kind::Software));
    }

    #[test]
    fn explicit_install_directory_wins_and_unsafe_exe_path_is_ignored() {
        let item = json!({ "InstallDirectory": "D:\\Tools\\WB", "PortableFolderName": "x", "PortableExeRelativePath": "..\\evil.exe", "ShortcutName": "WB" });
        assert_eq!(portable_defaults(&item, true), ("D:\\Tools\\WB".into(), String::new(), "WB".into()));
        let bad = json!({ "PortableFolderName": "a/../b", "PortableExeRelativePath": "C:\\x.exe" });
        let (dir, launch, _) = portable_defaults(&bad, true);
        assert!(!dir.contains('/') && launch.is_empty());
    }

    #[test]
    fn expands_environment_variables() {
        std::env::set_var("SAI_TEST_PF", "C:\\PF");
        assert_eq!(expand_env("%SAI_TEST_PF%\\App"), "C:\\PF\\App");
        assert_eq!(expand_env("%SAI_NOT_SET_X%\\a"), "%SAI_NOT_SET_X%\\a");
        assert_eq!(expand_env("100%"), "100%");
    }

    #[test]
    fn finds_portable_exe_by_name_and_skips_uninstallers() {
        let dir = std::env::temp_dir().join(format!("sai-pexe-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["WinBox.exe", "uninstall.exe", "other.exe"] { std::fs::write(dir.join(f), b"x").unwrap(); }
        assert!(portable_exe(&dir, "", &["WinBox".into()]).unwrap().ends_with("WinBox.exe"));
        assert!(portable_exe(&dir, "", &["Nothing".into()]).is_none());
        assert!(portable_exe(&dir, "{InstallDir}\\other.exe", &[]).unwrap().ends_with("other.exe"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn plain_items_are_unchanged() {
        assert_eq!(portable_defaults(&json!({ "Kind": "EXE", "DisplayName": "X" }), false), (String::new(), String::new(), String::new()));
    }

    #[test]
    fn any_zip_goes_to_program_files_with_desktop_shortcut() {
        let item = json!({ "Kind": "ZIP", "DisplayName": "Putty Tools" });
        assert_eq!(portable_defaults(&item, true), ("%ProgramFiles%\\Putty Tools".into(), String::new(), "Putty Tools".into()));
    }
}
