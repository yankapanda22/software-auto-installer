//! Install queue: items are installed one after another with scripts/install.ps1
//! (or PnPUtil for INF/folder drivers). Results go to the manifest and history.
use crate::catalog::driver_target;
use crate::model::{mode_of, name_of, workflow_of, wf_text};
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
    let launch = { let l = wf_text(&workflow, "LaunchPath"); if l.is_empty() { text(item, "LaunchPath") } else { l } };
    let timeout = workflow.get("TimeoutSeconds").and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))).unwrap_or(7200).clamp(30, 86400);
    let gen_base = wf_text(&workflow, "GeneratorSourceBase");
    let config = json!({
        "Mode": if auto { "Auto" } else { "Manual" },
        "LaunchFile": source.display().to_string(),
        "WorkingDirectory": source.parent().map(|p| p.display().to_string()).unwrap_or_default(),
        "LaunchArguments": args,
        "InstallDirectory": text(item, "InstallDirectory"),
        "AppName": name_of(item),
        "Base": store.base.display().to_string(),
        "ResultPath": folder.join("result.json"), "StopPath": folder.join("stop"), "CancelPath": folder.join("cancel"),
        "LogPath": folder.join("run.log"), "ProgressPath": folder.join("progress.json"),
        "Runtime": runtime.display().to_string(),
        "CreateShortcut": options.create_shortcut, "LaunchAfterInstall": options.launch_after_install,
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
    let spawned = paths::powershell_command()
        .args(["-NoProfile", "-STA", "-ExecutionPolicy", "Bypass", "-File"]).arg(script)
        .arg("-ConfigPath").arg(folder.join("config.json"))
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
                if let Some(path) = driver {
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
