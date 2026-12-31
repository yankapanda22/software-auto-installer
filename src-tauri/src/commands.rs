//! Lớp lệnh Tauri: giao diện gọi `invoke("tên_lệnh", {...})`. Mỗi lệnh trả JSON hoặc chuỗi lỗi tiếng Việt.
//! Việc nặng chạy trong `spawn_blocking` để cửa sổ không bị đơ.
use crate::catalog::{self, MapResult};
use crate::files;
use crate::installer::{self, Options, Queue, QueueItem, Status};
use crate::model::{self as m, group_of, human_size, items_of, mode_of, name_of, Kind};
use crate::paths;
use crate::state::App;
use crate::store::{number, text, Store, ROOTS};
use crate::winops::{self, CREATE_NO_WINDOW};
use crate::{browser, dns, history, updates, workflow};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tauri::State;

type R<T> = Result<T, String>;

async fn blocking<T, F>(f: F) -> R<T>
where
    T: Send + 'static,
    F: FnOnce() -> anyhow::Result<T> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?.map_err(|e| format!("{e:#}"))
}

fn err<E: std::fmt::Display>(e: E) -> String { e.to_string() }

// =================================================================== chung

#[tauri::command]
pub async fn boot(app: State<'_, App>) -> R<Value> {
    let app = app.inner().clone();
    blocking(move || {
        let store = app.snapshot();
        let counts: HashMap<&str, usize> = [Kind::Software, Kind::Driver, Kind::Addin].iter().map(|k| (k.code(), items_of(&store, *k).len())).collect();
        let runtime = app.runtime();
        Ok(json!({
            "version": env!("CARGO_PKG_VERSION"),
            "base": store.base.display().to_string(),
            "dataFound": !store.list("Apps").is_empty() || !store.list("Addins").is_empty(),
            "computer": std::env::var("COMPUTERNAME").unwrap_or_default(),
            "user": std::env::var("USERNAME").unwrap_or_default(),
            "counts": counts,
            "presets": store.list("Presets").len(),
            "runtimeOk": runtime.join("FlaUI.Core.dll").is_file(),
            "runtime": runtime.display().to_string(),
            "settings": store.settings,
        }))
    }).await
}

#[tauri::command]
pub async fn pick_files(title: Option<String>, filters: Option<Vec<(String, Vec<String>)>>, multiple: Option<bool>) -> R<Vec<String>> {
    blocking(move || {
        let mut dialog = rfd::FileDialog::new().set_title(title.unwrap_or_else(|| "Chọn file".into()));
        for (name, exts) in filters.unwrap_or_default() {
            let refs: Vec<&str> = exts.iter().map(String::as_str).collect();
            dialog = dialog.add_filter(name, refs.as_slice());
        }
        let picked = if multiple.unwrap_or(true) { dialog.pick_files().unwrap_or_default() } else { dialog.pick_file().into_iter().collect() };
        Ok(picked.into_iter().map(|p| p.display().to_string()).collect())
    }).await
}

#[tauri::command]
pub async fn pick_folder(title: Option<String>) -> R<Option<String>> {
    blocking(move || Ok(rfd::FileDialog::new().set_title(title.unwrap_or_else(|| "Chọn thư mục".into())).pick_folder().map(|p| p.display().to_string()))).await
}

#[tauri::command]
pub async fn save_file(title: Option<String>, name: String, ext: String) -> R<Option<String>> {
    blocking(move || Ok(rfd::FileDialog::new().set_title(title.unwrap_or_else(|| "Lưu file".into()))
        .set_file_name(name).add_filter(ext.to_uppercase(), &[ext.as_str()]).save_file().map(|p| p.display().to_string()))).await
}

fn is_runnable(path: &Path) -> bool {
    const RUNNABLE: &[&str] = &["exe", "msi", "msp", "mst", "msix", "appx", "msixbundle", "appxbundle", "bat", "cmd", "com", "pif", "scr",
        "ps1", "psm1", "psd1", "ps1xml", "vbs", "vbe", "vb", "js", "jse", "ws", "wsf", "wsh", "sct", "hta", "lnk", "url", "website", "scf",
        "shb", "reg", "cpl", "msc", "jar", "inf", "application", "appref-ms", "settingcontent-ms", "diagcab", "chm", "py", "pyw"];
    path.extension().map(|e| RUNNABLE.contains(&e.to_string_lossy().to_lowercase().as_str())).unwrap_or(false)
}

/// Mở file/thư mục bằng Explorer (chọn sẵn file nếu `select`).
#[tauri::command]
pub fn open_path(path: String, select: Option<bool>) -> R<()> {
    let target = PathBuf::from(&path);
    if !target.exists() { return Err(format!("Không tìm thấy {path}")); }
    // Explorer sẽ CHẠY file thực thi nếu mở thẳng (app đang có quyền Admin): với loại này chỉ cho "chọn file trong thư mục".
    if target.is_file() && !select.unwrap_or(false) && is_runnable(&target) {
        return Err("Không mở trực tiếp file chạy được. Dùng \"Hiện trong thư mục\" thay thế.".into());
    }
    let mut cmd = std::process::Command::new("explorer.exe");
    if select.unwrap_or(false) { cmd.arg(format!("/select,{}", target.display())); } else { cmd.arg(&target); }
    cmd.spawn().map(|_| ()).map_err(err)
}

#[tauri::command]
pub fn open_url(url: String) -> R<()> {
    if !url.starts_with("https://") && !url.starts_with("ms-settings:") { return Err("Chỉ mở liên kết https.".into()); }
    std::process::Command::new("rundll32.exe").args(["url.dll,FileProtocolHandler", &url])
        .creation_flags(CREATE_NO_WINDOW).spawn().map(|_| ()).map_err(err)
}

/// Mở công cụ Windows có sẵn (danh sách cố định).
#[tauri::command]
pub fn open_tool(name: String) -> R<()> {
    let (file, args): (&str, &[&str]) = match name.as_str() {
        "printers" => ("control.exe", &["printers"]),
        "devmgmt" => ("mmc.exe", &["devmgmt.msc"]),
        "appwiz" => ("control.exe", &["appwiz.cpl"]),
        "sysdm" => ("control.exe", &["sysdm.cpl"]),
        "ncpa" => ("control.exe", &["ncpa.cpl"]),
        "security" => ("explorer.exe", &["windowsdefender:"]),
        "rstrui" => ("rstrui.exe", &[]),
        "insider" => ("explorer.exe", &["ms-settings:windowsinsider"]),
        "update" => ("explorer.exe", &["ms-settings:windowsupdate"]),
        _ => return Err("Công cụ không hợp lệ.".into()),
    };
    std::process::Command::new(file).args(args).spawn().map(|_| ()).map_err(err)
}

/// Thao tác Windows qua scripts/windows.ps1 (chỉ các operation trong danh sách trắng của winops).
#[tauri::command]
pub async fn winop(op: String, args: Option<Value>) -> R<Value> {
    if winops::INTERNAL_ONLY.contains(&op.as_str()) { return Err("Thao tác này chỉ dùng nội bộ.".into()); }
    blocking(move || winops::run(&op, args.unwrap_or(json!({})))).await
}

// =================================================================== cài đặt

const SETTING_KEYS: &[&str] = &[
    "SetupRoot", "ArchiveRoot", "KeyRoot", "AddinRoot", "DriverRoot", "Theme", "Accent", "AutoUpdateOnStart",
    "StopOnError", "CreateShortcut", "LaunchAfterInstall", "ConfirmUninstall", "LibraryColumns",
];

#[tauri::command]
pub async fn settings_save(app: State<'_, App>, patch: Value) -> R<Value> {
    let app = app.inner().clone();
    blocking(move || {
        let Some(map) = patch.as_object() else { anyhow::bail!("Dữ liệu cài đặt không hợp lệ.") };
        let base = app.base();
        // Kiểm tra (và tạo thư mục kho) cho mọi khóa trước, ngoài khóa store; chỉ áp dụng khi tất cả hợp lệ,
        // để một thư mục bị từ chối không để lại các khóa khác đã đổi trong bộ nhớ.
        let mut accepted = Vec::new();
        for (key, value) in map {
            if !SETTING_KEYS.contains(&key.as_str()) { continue; }
            if ROOTS.iter().any(|(k, _)| *k == key.as_str()) {
                let v = value.as_str().unwrap_or("").trim();
                if v.is_empty() { anyhow::bail!("Thư mục kho không được để trống."); }
                if v.len() > 240 || v.contains(['<', '>', '"', '|', '?', '*']) { anyhow::bail!("Đường dẫn thư mục kho không hợp lệ: {v}"); }
                let path = PathBuf::from(v);
                let full = if path.is_absolute() { path } else { base.join(path) };
                std::fs::create_dir_all(&full).map_err(|e| anyhow::anyhow!("Không tạo/ghi được thư mục {}: {e}", full.display()))?;
                accepted.push((key.clone(), Value::String(v.to_string())));
            } else {
                accepted.push((key.clone(), value.clone()));
            }
        }
        let mut store = app.store.lock().unwrap_or_else(|e| e.into_inner());
        for (key, value) in accepted { store.set_setting(&key, value); }
        store.save_settings()?;
        Ok(store.settings.clone())
    }).await
}

#[tauri::command]
pub async fn set_data_root(app: State<'_, App>, path: String) -> R<Value> {
    let app = app.inner().clone();
    blocking(move || {
        let dir = PathBuf::from(path.trim());
        if !dir.is_dir() { anyhow::bail!("Thư mục không tồn tại."); }
        // Đổi thư viện giữa chừng sẽ làm tác vụ đang chạy ghi kết quả sang thư viện mới.
        if app.queue.lock().unwrap_or_else(|e| e.into_inner()).running { anyhow::bail!("Hàng đợi cài đặt đang chạy. Đợi xong hoặc dừng trước khi đổi thư viện."); }
        if app.job_busy.load(Ordering::SeqCst) { anyhow::bail!("Đang có tác vụ file chạy. Đợi xong trước khi đổi thư viện."); }
        if app.recording.lock().unwrap_or_else(|e| e.into_inner()).is_some() { anyhow::bail!("Đang ghi thao tác. Dừng ghi trước khi đổi thư viện."); }
        if matches!(app.updates.lock().unwrap_or_else(|e| e.into_inner()).auto.phase, 1 | 3 | 4) { anyhow::bail!("Đang kiểm tra/cập nhật phần mềm. Đợi xong trước khi đổi thư viện."); }
        let store = Store::load(&dir)?;
        paths::set_configured_root(&dir)?;
        let beside = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.join("data-root.txt")));
        if let Some(file) = beside.filter(|f| f.exists()) { let _ = std::fs::write(file, dir.display().to_string()); }
        *app.store.lock().unwrap_or_else(|e| e.into_inner()) = store;
        *app.runtime.lock().unwrap_or_else(|e| e.into_inner()) = paths::runtime_dir(&dir);
        app.updates.lock().unwrap_or_else(|e| e.into_inner()).cache_loaded = false;
        Ok(json!({ "base": dir.display().to_string() }))
    }).await
}

// =================================================================== thư viện

fn row(store: &Store, item: &Value, kind: Kind, installed: &HashMap<String, catalog::Program>) -> Value {
    let id = text(item, "Id");
    let path = store.resolve_entry(item);
    let exists = path.as_ref().map(|p| p.exists()).unwrap_or(false);
    let size = number(item, "Size");
    let workflow = m::workflow_of(item);
    let key_source = m::wf_text(&workflow, "KeySource");
    let auto = mode_of(item) == "Auto";
    let steps = item.get("AutomationSteps").or_else(|| workflow.get("AutomationSteps")).and_then(Value::as_array).map(|a| a.len()).unwrap_or(0);
    let program = installed.get(&id);
    let version = { let v = text(item, "PackageVersion"); if v.is_empty() { text(item, "Version") } else { v } };
    let installed_version = program.map(|p| if p.version.is_empty() { "Đã cài".to_string() } else { p.version.clone() }).unwrap_or_default();
    let path_text = path.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|e| e.to_string());
    json!({
        "id": id, "name": name_of(item), "group": group_of(item, kind), "mode": mode_of(item),
        "ext": text(item, "Kind").to_uppercase(), "size": size, "sizeText": if size > 0 { human_size(size) } else { String::new() },
        "path": path_text, "exists": exists, "version": version, "installed": installed_version,
        "installedName": program.map(|p| p.name.clone()).unwrap_or_default(),
        "last": item.get("LastInstall").cloned().unwrap_or(Value::Null),
        "steps": steps, "args": m::wf_text(&workflow, "InstallerArguments"),
        "needsKey": auto && (key_source.is_empty() || key_source == "Prompt"),
        "installable": m::installable(item, kind) || store.resolve_entry(item).map(|p| m::is_font_source(&p)).unwrap_or(false), "reference": item.get("IsReferenceOnly").and_then(Value::as_bool).unwrap_or(false),
        "notes": text(item, "Notes"), "detect": text(item, "DetectName"), "addedAt": text(item, "AddedAt"),
        "online": item.get("IsOnlineInstaller").and_then(Value::as_bool).unwrap_or(false),
    })
}

#[tauri::command]
pub async fn library_list(app: State<'_, App>, kind: String) -> R<Value> {
    let app = app.inner().clone();
    blocking(move || {
        let kind = Kind::parse(&kind);
        let store = app.snapshot();
        let installed = app.matches(kind);
        let rows: Vec<Value> = items_of(&store, kind).iter().map(|item| row(&store, item, kind, &installed)).collect();
        let scanned = app.installed.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|i| i.scanned_at.clone()).unwrap_or_default();
        Ok(json!({
            "rows": rows, "groups": catalog::groups(&store, kind),
            "presets": store.list("Presets").iter().map(|p| json!({ "id": text(p, "Id"), "name": text(p, "Name"), "ids": catalog::preset_ids(p) })).collect::<Vec<_>>(),
            "scannedAt": scanned, "scanning": app.scanning.load(Ordering::SeqCst),
        }))
    }).await
}

/// Mở trang thư viện → tự đọc lại phần mềm đã cài (không có nút quét). Kết quả về qua sự kiện "installed".
#[tauri::command]
pub fn installed_refresh(app: State<'_, App>) { app.scan_installed_async(); }

#[tauri::command]
pub async fn programs_list(app: State<'_, App>, refresh: Option<bool>) -> R<Value> {
    let app = app.inner().clone();
    blocking(move || {
        let installed = if refresh.unwrap_or(false) || app.installed.lock().unwrap_or_else(|e| e.into_inner()).is_none() { app.scan_installed()? }
            else { app.installed.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default() };
        Ok(json!({ "programs": installed.programs, "scannedAt": installed.scanned_at }))
    }).await
}

#[tauri::command]
pub async fn library_add(app: State<'_, App>, kind: String, paths: Vec<String>) -> R<usize> {
    let app = app.inner().clone();
    blocking(move || {
        let list: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
        let versions = catalog::file_versions(&list); // đọc trước, không giữ khóa store
        let mut store = app.store.lock().unwrap_or_else(|e| e.into_inner());
        catalog::add_entries(&mut store, &list, Kind::parse(&kind), &versions)
    }).await
}

#[tauri::command]
pub async fn library_remove(app: State<'_, App>, ids: Vec<String>, delete_files: Option<bool>) -> R<Value> {
    let app = app.inner().clone();
    blocking(move || {
        let (mut recycled, mut kept, mut failed, mut ids) = (0, Vec::new(), Vec::new(), ids);
        if delete_files.unwrap_or(false) {
            if app.queue.lock().unwrap_or_else(|e| e.into_inner()).running || app.job_busy.load(Ordering::SeqCst)
                || matches!(app.updates.lock().unwrap_or_else(|e| e.into_inner()).auto.phase, 1 | 3 | 4) {
                anyhow::bail!("Đang cài, cập nhật hoặc xử lý file. Đợi xong rồi mới xóa bộ cài.");
            }
            let (files, shared) = catalog::deletable(&app.snapshot(), &ids);
            kept = shared;
            for (id, path, root) in files {
                match winops::run("library.recycle", json!({ "path": path, "root": root })) {
                    Ok(_) => recycled += 1,
                    // Không xóa được file thì giữ mục trong thư viện để thử lại.
                    Err(error) => { failed.push(error.to_string().lines().next().unwrap_or("").to_string()); ids.retain(|x| *x != id); }
                }
            }
        }
        catalog::remove(&mut app.store.lock().unwrap_or_else(|e| e.into_inner()), &ids)?;
        Ok(json!({ "removed": ids.len(), "recycled": recycled, "kept": kept, "failed": failed }))
    }).await
}

#[tauri::command]
pub async fn library_set_group(app: State<'_, App>, kind: String, ids: Vec<String>, name: String) -> R<()> {
    let app = app.inner().clone();
    blocking(move || catalog::set_category(&mut app.store.lock().unwrap_or_else(|e| e.into_inner()), Kind::parse(&kind), &ids, &name)).await
}

#[tauri::command]
pub async fn library_update_item(app: State<'_, App>, id: String, display: String, detect: String, notes: String) -> R<()> {
    let app = app.inner().clone();
    blocking(move || catalog::update_item(&mut app.store.lock().unwrap_or_else(|e| e.into_inner()), &id, &display, &detect, &notes)).await
}

#[tauri::command]
pub async fn preset_save(app: State<'_, App>, id: Option<String>, name: String, ids: Vec<String>) -> R<()> {
    let app = app.inner().clone();
    blocking(move || catalog::save_preset(&mut app.store.lock().unwrap_or_else(|e| e.into_inner()), id.as_deref(), &name, &ids)).await
}

#[tauri::command]
pub async fn preset_remove(app: State<'_, App>, id: String) -> R<()> {
    let app = app.inner().clone();
    blocking(move || catalog::remove_preset(&mut app.store.lock().unwrap_or_else(|e| e.into_inner()), &id)).await
}

#[tauri::command]
pub async fn library_export_csv(app: State<'_, App>) -> R<String> {
    let app = app.inner().clone();
    blocking(move || {
        let store = app.snapshot();
        let items = store.all_items();
        let installed = catalog::match_installed(&items, &app.programs());
        Ok(catalog::export_csv(&store, &installed, &store.base.join("Exports"))?.display().to_string())
    }).await
}

// =================================================================== quy trình

#[tauri::command]
pub async fn workflow_get(app: State<'_, App>, id: String) -> R<Value> {
    let app = app.inner().clone();
    blocking(move || workflow::get(&app, &id)).await
}

#[tauri::command]
pub async fn workflow_save(app: State<'_, App>, id: String, data: Value) -> R<()> {
    let app = app.inner().clone();
    blocking(move || workflow::save(&app, &id, &data)).await
}

#[tauri::command]
pub async fn workflow_clear(app: State<'_, App>, id: String, after: bool) -> R<()> {
    let app = app.inner().clone();
    blocking(move || workflow::clear_steps(&app, &id, after)).await
}

#[tauri::command]
pub async fn workflow_record(app: State<'_, App>, id: String, after: bool) -> R<()> {
    let app = app.inner().clone();
    blocking(move || workflow::record_start(&app, &id, after)).await
}

#[tauri::command]
pub fn workflow_record_stop(app: State<'_, App>, cancel: bool) -> R<()> {
    workflow::record_stop(app.inner(), cancel).map_err(err)
}

// =================================================================== hàng đợi cài đặt

fn queue_payload(app: &App) -> Value {
    let q = app.queue.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let done = q.items.iter().filter(|i| !matches!(i.status, Status::Pending | Status::Running)).count();
    let total = q.items.len();
    json!({ "items": q.items, "running": q.running, "stopOnError": q.stop_on_error, "done": done, "total": total })
}

#[tauri::command]
pub fn queue_state(app: State<'_, App>) -> Value { queue_payload(app.inner()) }

#[tauri::command]
pub fn queue_start(app: State<'_, App>, ids: Vec<String>, keys: Option<HashMap<String, String>>, options: Option<Value>) -> R<Value> {
    let app = app.inner().clone();
    if ids.is_empty() { return Err("Chưa chọn mục nào để cài.".into()); }
    let options = options.unwrap_or(json!({}));
    let flag = |k: &str, d: bool| options.get(k).and_then(Value::as_bool).unwrap_or(d);
    let opts = Options {
        stop_on_error: flag("stopOnError", false),
        create_shortcut: flag("createShortcut", true),
        launch_after_install: flag("launchAfterInstall", false),
    };
    let keys = keys.unwrap_or_default();
    let store = app.snapshot();
    let items: Vec<QueueItem> = ids.iter().filter_map(|id| store.find(id).map(|item| QueueItem {
        id: id.clone(), name: name_of(&item), status: Status::Pending, message: String::new(), stage: String::new(),
        percent: 0.0, reboot: false, license_key: keys.get(id).cloned().unwrap_or_default(),
    })).collect();
    if items.is_empty() { return Err("Các mục đã chọn không còn trong thư viện.".into()); }
    {
        // Kiểm tra và đặt `running` trong cùng một lần khóa để hai lệnh đồng thời không cùng bắt đầu.
        let mut q = app.queue.lock().unwrap_or_else(|e| e.into_inner());
        if q.running { return Err("Đang có hàng đợi cài đặt chạy. Đợi xong hoặc dừng trước.".into()); }
        *q = Queue { items, running: true, stop_on_error: opts.stop_on_error };
    }
    app.queue_cancel.store(false, Ordering::SeqCst);
    let notify_app = app.clone();
    let notify: Arc<dyn Fn() + Send + Sync> = Arc::new(move || notify_app.emit("queue", queue_payload(&notify_app)));
    let worker = app.clone();
    std::thread::spawn(move || {
        installer::run_queue(worker.store.clone(), worker.queue.clone(), worker.install_script.clone(), worker.runtime(), opts,
            worker.queue_cancel.clone(), notify);
        worker.emit("queue", queue_payload(&worker));
        worker.emit("library", json!({}));
        let _ = worker.scan_installed();
    });
    Ok(queue_payload(&app))
}

#[tauri::command]
pub fn queue_cancel(app: State<'_, App>) {
    app.queue_cancel.store(true, Ordering::SeqCst);
    app.toast("Đang dừng: mục đang cài sẽ được báo hủy; installer không bị tắt cưỡng bức.", false);
}

#[tauri::command]
pub fn queue_clear(app: State<'_, App>) -> R<Value> {
    let mut q = app.queue.lock().unwrap_or_else(|e| e.into_inner());
    if q.running { return Err("Hàng đợi đang chạy.".into()); }
    *q = Queue::default();
    drop(q);
    Ok(queue_payload(app.inner()))
}

// =================================================================== kho dữ liệu (file)

struct JobGuard(App);
impl Drop for JobGuard {
    fn drop(&mut self) {
        self.0.job_busy.store(false, Ordering::SeqCst);
        self.0.emit("job", json!({ "active": false }));
    }
}

fn begin_job(app: &App, title: &str) -> anyhow::Result<JobGuard> {
    if app.job_busy.swap(true, Ordering::SeqCst) { anyhow::bail!("Đang có một tác vụ file khác chạy."); }
    app.job_cancel.store(false, Ordering::SeqCst);
    app.emit("job", json!({ "active": true, "title": title, "message": "Đang chuẩn bị…", "progress": null }));
    Ok(JobGuard(app.clone()))
}

fn progress_fn(app: &App, title: &str) -> impl Fn(&str, Option<f32>) {
    let app = app.clone();
    let title = title.to_string();
    let last = std::sync::Mutex::new(std::time::Instant::now() - std::time::Duration::from_secs(1));
    move |message: &str, value: Option<f32>| {
        let mut last = last.lock().unwrap_or_else(|e| e.into_inner());
        if last.elapsed() < std::time::Duration::from_millis(150) { return; }
        *last = std::time::Instant::now();
        app.emit("job", json!({ "active": true, "title": title, "message": message, "progress": value }));
    }
}

#[tauri::command]
pub fn job_cancel(app: State<'_, App>) { app.job_cancel.store(true, Ordering::SeqCst); }

#[tauri::command]
pub async fn files_verify(app: State<'_, App>) -> R<Value> {
    let app = app.inner().clone();
    blocking(move || {
        let (checked, rows) = files::verify(&app.snapshot());
        Ok(json!({ "checked": checked, "rows": rows }))
    }).await
}

#[tauri::command]
pub async fn files_arrange(app: State<'_, App>, ids: Vec<String>) -> R<Value> {
    let app = app.inner().clone();
    blocking(move || {
        let _guard = begin_job(&app, "Sắp xếp vào kho")?;
        let progress = progress_fn(&app, "Sắp xếp vào kho");
        let report = files::arrange(&app.store, &ids, &progress, &app.job_cancel)?;
        app.emit("library", json!({}));
        Ok(json!(report))
    }).await
}

#[tauri::command]
pub async fn files_backup(app: State<'_, App>, output: String) -> R<String> {
    let app = app.inner().clone();
    blocking(move || {
        let _guard = begin_job(&app, "Sao lưu portable")?;
        let progress = progress_fn(&app, "Sao lưu portable");
        let store = app.snapshot();
        files::backup(&store, Path::new(&output), &progress, &app.job_cancel)
    }).await
}

#[tauri::command]
pub async fn files_restore(app: State<'_, App>, zip: String, parent: String) -> R<String> {
    let app = app.inner().clone();
    blocking(move || {
        let _guard = begin_job(&app, "Khôi phục từ bản sao lưu")?;
        let progress = progress_fn(&app, "Khôi phục từ bản sao lưu");
        Ok(files::restore(Path::new(&zip), Path::new(&parent), &progress, &app.job_cancel)?.display().to_string())
    }).await
}

#[tauri::command]
pub async fn files_relink_scan(app: State<'_, App>, root: String) -> R<Vec<MapResult>> {
    let app = app.inner().clone();
    blocking(move || {
        let _guard = begin_job(&app, "Tìm lại file bị di chuyển")?;
        Ok(catalog::map_scan(&app.snapshot(), Path::new(&root)))
    }).await
}

#[tauri::command]
pub async fn files_relink_apply(app: State<'_, App>, rows: Vec<MapResult>) -> R<usize> {
    let app = app.inner().clone();
    blocking(move || catalog::map_apply(&mut app.store.lock().unwrap_or_else(|e| e.into_inner()), &rows)).await
}

// =================================================================== lịch sử

#[tauri::command]
pub fn history_list(app: State<'_, App>, limit: Option<usize>) -> Vec<Value> { history::list(&app.base(), limit.unwrap_or(500)) }

#[tauri::command]
pub fn history_log(app: State<'_, App>, path: String) -> R<String> { history::read_log(&app.base(), &path).map_err(err) }

#[tauri::command]
pub fn history_archive(app: State<'_, App>) -> R<()> { history::archive(&app.base()).map_err(err) }

// =================================================================== mạng, trình duyệt

#[tauri::command]
pub async fn dns_run(mode: i32, domain: String, suffixes: String, prefixes: String, limit: usize) -> R<Value> {
    blocking(move || {
        let started = std::time::Instant::now();
        let (hits, tested) = dns::run(mode, &domain, &suffixes, &prefixes, limit)?;
        Ok(json!({ "hits": hits, "tested": tested, "ms": started.elapsed().as_millis() as u64 }))
    }).await
}

#[tauri::command]
pub async fn browser_list() -> R<Value> {
    blocking(|| Ok(json!(browser::profiles().iter().map(|p| json!({
        "name": p.name, "path": p.path.display().to_string(), "exists": p.exists, "running": p.running,
        "backups": p.backups.iter().map(|(path, stamp)| json!({ "path": path.display().to_string(), "at": stamp })).collect::<Vec<_>>(),
    })).collect::<Vec<_>>()))).await
}

#[tauri::command]
pub async fn browser_action(name: String, action: String) -> R<String> {
    blocking(move || {
        let profiles = browser::profiles();
        let profile = profiles.iter().find(|p| p.name == name).ok_or_else(|| anyhow::anyhow!("Trình duyệt không hợp lệ."))?;
        match action.as_str() { "reset" => browser::reset(profile), "restore" => browser::restore_latest(profile), _ => anyhow::bail!("Thao tác không hợp lệ.") }
    }).await
}

// =================================================================== cập nhật

#[tauri::command]
pub async fn updates_list(app: State<'_, App>, group: String) -> R<Value> {
    let app = app.inner().clone();
    blocking(move || Ok(updates::overview(&app, &group))).await
}

#[tauri::command]
pub fn updates_check(app: State<'_, App>, keys: Vec<String>) { updates::check(app.inner(), keys); }

#[tauri::command]
pub fn updates_check_all(app: State<'_, App>, group: String, force: Option<bool>) { updates::check_group(app.inner(), &group, force.unwrap_or(false)); }

#[tauri::command]
pub fn updates_scan_devices(app: State<'_, App>) { updates::reset_drivers(app.inner()); }

#[tauri::command]
pub async fn updates_download(app: State<'_, App>, key: String) -> R<Value> {
    let app = app.inner().clone();
    blocking(move || updates::download(&app, &key)).await
}

#[tauri::command]
pub async fn updates_install(app: State<'_, App>, key: String, path: String) -> R<Value> {
    let app = app.inner().clone();
    blocking(move || updates::install(&app, &key, &path)).await
}

#[tauri::command]
pub async fn updates_replace_library(app: State<'_, App>, key: String, path: String) -> R<Value> {
    let app = app.inner().clone();
    blocking(move || updates::replace_downloaded(&app, &key, &path)).await
}

#[tauri::command]
pub async fn updates_wu_install(app: State<'_, App>, update_id: String) -> R<String> {
    let app = app.inner().clone();
    blocking(move || {
        let result = winops::run("driver.wu.install", json!({ "updateId": update_id }));
        updates::reset_drivers(&app);
        Ok(winops::message(&result?, "Đã cài driver."))
    }).await
}

#[tauri::command]
pub async fn updates_source_add(app: State<'_, App>, name: String, id: String) -> R<()> {
    let app = app.inner().clone();
    blocking(move || updates::add_source(&app, &name, &id)).await
}

#[tauri::command]
pub async fn updates_source_remove(app: State<'_, App>, id: String) -> R<()> {
    let app = app.inner().clone();
    blocking(move || updates::remove_source(&app, &id)).await
}

#[tauri::command]
pub fn updates_auto_start(app: State<'_, App>, startup: Option<bool>) { updates::auto_start(app.inner(), startup.unwrap_or(false)); }

#[tauri::command]
pub fn updates_auto_state(app: State<'_, App>) -> Value { updates::auto_state(app.inner()) }

#[tauri::command]
pub fn updates_auto_run(app: State<'_, App>, keys: Vec<String>) -> R<()> { updates::auto_run(app.inner(), keys).map_err(err) }

#[tauri::command]
pub fn updates_auto_cancel(app: State<'_, App>) { updates::auto_cancel(app.inner()); }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn runnable_files_are_detected() {
        assert!(is_runnable(Path::new("C:\\x\\Setup.EXE")));
        assert!(is_runnable(Path::new("a.ps1")));
        assert!(!is_runnable(Path::new("notes.txt")));
        assert!(!is_runnable(Path::new("folder")));
    }
}
