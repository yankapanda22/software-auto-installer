//! Quy trình cài của từng mục: Manual/Auto, tham số silent, key, thao tác sau cài, ghi thao tác bằng FlaUI.
use crate::model::{self as m, mode_of, name_of};
use crate::paths;
use crate::state::App;
use crate::store::{atomic_write, read_json, text};
use crate::winops::CREATE_NO_WINDOW;
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;

pub const KEY_SOURCES: [&str; 4] = ["Prompt", "Text", "Generator", "None"];

fn count(item: &Value, key: &str) -> usize {
    let workflow = m::workflow_of(item);
    item.get(key).or_else(|| workflow.get(key)).and_then(Value::as_array).map(|a| a.len()).unwrap_or(0)
}

pub fn get(app: &App, id: &str) -> Result<Value> {
    let store = app.snapshot();
    let item = store.find(id).ok_or_else(|| anyhow!("Không tìm thấy mục."))?;
    let w = m::workflow_of(&item);
    let launch = { let l = m::wf_text(&w, "LaunchPath"); if l.is_empty() { text(&item, "LaunchPath") } else { l } };
    let timeout = { let t = m::wf_text(&w, "TimeoutSeconds"); if t.is_empty() { "7200".into() } else { t } };
    let key_source = { let k = m::wf_text(&w, "KeySource"); if KEY_SOURCES.contains(&k.as_str()) { k } else { "Prompt".into() } };
    let file = store.resolve_entry(&item).map(|p| p.display().to_string()).unwrap_or_default();
    let recording = app.recording.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(rid, _, after)| json!({ "id": rid, "after": after }));
    Ok(json!({
        "id": id, "name": name_of(&item), "file": file, "kind": text(&item, "Kind"),
        "mode": mode_of(&item), "args": m::wf_text(&w, "InstallerArguments"), "dir": text(&item, "InstallDirectory"),
        "launch": launch, "launchArgs": m::wf_text(&w, "LaunchArgumentsAfterInstall"), "timeout": timeout,
        "keySource": key_source, "keyText": crate::secret::unprotect(&m::wf_text(&w, "KeyText")).unwrap_or_default(),
        "gen": m::wf_text(&w, "GeneratorPath"), "genOut": m::wf_text(&w, "GeneratorOutputFile"),
        "genArgs": m::wf_text(&w, "GeneratorArguments"), "genAfter": m::wf_text(&w, "GeneratorStage") == "AfterLaunch",
        "strip": item.get("StripSingleRoot").and_then(Value::as_bool).unwrap_or(false),
        "actions": item.get("PostInstallActions").cloned().unwrap_or(json!([])),
        "resources": item.get("Resources").cloned().unwrap_or(json!([])),
        "steps": count(&item, "AutomationSteps"), "afterSteps": count(&item, "AfterLaunchSteps"),
        "recordedAt": text(&item, "AutomationRecordedAt"),
        "runtimeOk": app.runtime().join("Record-Installer.ps1").is_file() && app.runtime().join("FlaUI.Core.dll").is_file(),
        "recording": recording,
    }))
}

pub fn save(app: &App, id: &str, data: &Value) -> Result<()> {
    let timeout = text(data, "timeout");
    let timeout = timeout.trim();
    let timeout_value = if timeout.is_empty() { Value::Null } else {
        let t: u64 = timeout.parse().map_err(|_| anyhow!("Thời gian chờ phải là số giây."))?;
        if !(30..=86400).contains(&t) { bail!("Thời gian chờ phải từ 30 đến 86400 giây."); }
        json!(t)
    };
    let mode = if text(data, "mode") == "Auto" { "Auto" } else { "Manual" };
    let key_source = text(data, "keySource");
    let key_source = if KEY_SOURCES.contains(&key_source.as_str()) { key_source } else { "Prompt".into() };
    let actions = data.get("actions").filter(|v| v.is_array()).cloned().unwrap_or(json!([]));
    let resources = data.get("resources").filter(|v| v.is_array()).cloned().unwrap_or(json!([]));
    let mut store = app.store.lock().unwrap_or_else(|e| e.into_inner());
    let item = store.find_mut(id).ok_or_else(|| anyhow!("Không tìm thấy mục."))?;
    item["WorkflowMode"] = json!(mode);
    item["InstallDirectory"] = json!(text(data, "dir").trim());
    item["PostInstallActions"] = actions;
    item["Resources"] = resources;
    if text(item, "Kind").eq_ignore_ascii_case("zip") {
        item["StripSingleRoot"] = json!(data.get("strip").and_then(Value::as_bool).unwrap_or(false));
    }
    if !item.get("WorkflowV19").map(Value::is_object).unwrap_or(false) { item["WorkflowV19"] = json!({}); }
    let w = &mut item["WorkflowV19"];
    w["InstallerArguments"] = json!(text(data, "args").trim());
    w["LaunchPath"] = json!(text(data, "launch").trim());
    w["LaunchArgumentsAfterInstall"] = json!(text(data, "launchArgs").trim());
    if !timeout_value.is_null() { w["TimeoutSeconds"] = timeout_value; }
    w["KeySource"] = json!(key_source);
    w["KeyText"] = json!(crate::secret::protect(&text(data, "keyText"))?);
    w["GeneratorPath"] = json!(text(data, "gen").trim());
    w["GeneratorOutputFile"] = json!(text(data, "genOut").trim());
    w["GeneratorArguments"] = json!(text(data, "genArgs").trim());
    w["GeneratorStage"] = json!(if data.get("genAfter").and_then(Value::as_bool).unwrap_or(false) { "AfterLaunch" } else { "BeforeSetup" });
    store.save_manifest()
}

pub fn clear_steps(app: &App, id: &str, after: bool) -> Result<()> {
    let mut store = app.store.lock().unwrap_or_else(|e| e.into_inner());
    let item = store.find_mut(id).ok_or_else(|| anyhow!("Không tìm thấy mục."))?;
    let key = if after { "AfterLaunchSteps" } else { "AutomationSteps" };
    item[key] = json!([]);
    if let Some(w) = item.get_mut("WorkflowV19").and_then(Value::as_object_mut) { w.remove(key); }
    if let Some(w) = item.get_mut("Workflow").and_then(Value::as_object_mut) { w.remove(key); }
    store.save_manifest()
}

/// Bắt đầu ghi thao tác: mở bộ cài (hoặc app sau cài) và ghi lại từng cú bấm bằng FlaUI.
pub fn record_start(app: &App, id: &str, after: bool) -> Result<()> {
    if app.recording.lock().unwrap_or_else(|e| e.into_inner()).is_some() { bail!("Đang ghi một quy trình khác."); }
    let store = app.snapshot();
    let item = store.find(id).ok_or_else(|| anyhow!("Không tìm thấy mục."))?;
    let w = m::workflow_of(&item);
    let file = if after {
        PathBuf::from(m::wf_text(&w, "LaunchPath").replace("{InstallDir}", &text(&item, "InstallDirectory")))
    } else { store.resolve_entry(&item)? };
    let ext = file.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if ext != "exe" && ext != "msi" {
        bail!("{}", if after { "Nhập \"File mở sau khi cài\" (.exe) rồi lưu trước khi ghi bước mở app." } else { "Chỉ ghi được bộ cài EXE/MSI." });
    }
    if !file.exists() { bail!("Không tìm thấy {}", file.display()); }
    let runtime = app.runtime();
    for name in ["Record-Installer.ps1", "FlaUI.Core.dll", "FlaUI.UIA3.dll", "Interop.UIAutomationClient.dll"] {
        if !runtime.join(name).exists() { bail!("Thiếu {name} trong {}. Copy thư mục runtime của bản 19 vào cạnh EXE.", runtime.display()); }
    }
    let folder = store.base.join("Data").join("Workflows").join(paths::segment(id)).join(format!("record-{}", chrono::Utc::now().timestamp_millis()));
    std::fs::create_dir_all(&folder)?;
    let msi = ext == "msi";
    let windir = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    let config = json!({
        "LaunchFile": if msi { format!("{windir}\\System32\\msiexec.exe") } else { file.display().to_string() },
        "LaunchArguments": if msi { format!("/i \"{}\"", file.display()) } else if after { m::wf_text(&w, "LaunchArgumentsAfterInstall") } else { m::wf_text(&w, "InstallerArguments") },
        "WorkingDirectory": file.parent().map(|p| p.display().to_string()).unwrap_or_default(),
        "ResultPath": folder.join("recording.json"), "LogPath": folder.join("recording.log"),
        "StopPath": folder.join("stop"), "CancelPath": folder.join("cancel")
    });
    atomic_write(&folder.join("config.json"), &config)?;
    let mut child = paths::powershell_command()
        .args(["-NoProfile", "-STA", "-ExecutionPolicy", "Bypass", "-File"]).arg(runtime.join("Record-Installer.ps1"))
        .arg("-ConfigPath").arg(folder.join("config.json"))
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;
    *app.recording.lock().unwrap_or_else(|e| e.into_inner()) = Some((id.to_string(), folder.clone(), after));
    app.emit("recording", json!({ "id": id, "active": true }));
    let app = app.clone();
    let id = id.to_string();
    std::thread::spawn(move || {
        let _ = child.wait();
        *app.recording.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let result = finish(&app, &id, &folder, after);
        match result {
            Ok(message) => app.toast(message, false),
            Err(error) => app.toast(error.to_string(), true),
        }
        app.emit("recording", json!({ "id": id, "active": false }));
    });
    Ok(())
}

/// Dừng ghi (lưu bản ghi) hoặc hủy (không lưu).
pub fn record_stop(app: &App, cancel: bool) -> Result<()> {
    let Some((_, folder, _)) = app.recording.lock().unwrap_or_else(|e| e.into_inner()).clone() else { bail!("Không có bản ghi nào đang chạy.") };
    std::fs::write(folder.join(if cancel { "cancel" } else { "stop" }), "1")?;
    Ok(())
}

fn finish(app: &App, id: &str, folder: &std::path::Path, after: bool) -> Result<String> {
    let recording = read_json(&folder.join("recording.json"))?.ok_or_else(|| anyhow!("Chưa có bản ghi (đã hủy hoặc bộ cài đóng quá sớm)."))?;
    if recording.get("Success").and_then(Value::as_bool) != Some(true) {
        let e = text(&recording, "Error");
        bail!("{}", if e.is_empty() { "Đã hủy bản ghi, quy trình giữ nguyên.".to_string() } else { e });
    }
    let steps = recording.get("Steps").cloned().unwrap_or(json!([]));
    let n = steps.as_array().map(|a| a.len()).unwrap_or(0);
    let mut store = app.store.lock().unwrap_or_else(|e| e.into_inner());
    let item = store.find_mut(id).ok_or_else(|| anyhow!("Không tìm thấy mục."))?;
    let name = name_of(item);
    item[if after { "AfterLaunchSteps" } else { "AutomationSteps" }] = steps;
    item["AutomationRecordedAt"] = json!(text(&recording, "RecordedAt"));
    store.save_manifest()?;
    Ok(format!("Đã lưu {n} bước ghi cho {name}."))
}
