//! Long file jobs. Safety rules carried over from v19:
//!  * a source is deleted only after the destination hash matches AND the manifest is saved;
//!  * same name + same hash => keep one copy; same name + different hash => unique new name;
//!  * backup ZIPs carry a hashed manifest; restore always extracts into a NEW folder.
use crate::model::{group_of, kind_of, name_of, Kind};
use crate::paths::{segment, within};
use crate::store::{number, read_json, text, Store, ROOTS};
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub type Progress<'a> = &'a dyn Fn(&str, Option<f32>);

fn cancelled(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) { bail!("Đã hủy; nguồn vẫn nguyên vẹn."); }
    Ok(())
}

pub fn hash_file(path: &Path, cancel: &AtomicBool) -> Result<String> {
    let mut file = std::fs::File::open(path).with_context(|| format!("Không mở được {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        cancelled(cancel)?;
        let n = file.read(&mut buffer)?;
        if n == 0 { break; }
        hasher.update(&buffer[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn unique(path: &Path) -> PathBuf {
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    path.with_file_name(format!("{stem}-{}{ext}", &uuid::Uuid::new_v4().simple().to_string()[..8]))
}

fn files_in(root: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for entry in walkdir::WalkDir::new(root).follow_links(false) {
        let entry = entry?;
        if entry.file_type().is_symlink() { bail!("Không đi theo symbolic link: {}", entry.path().display()); }
        if entry.file_type().is_file() { out.push(entry.into_path()); }
    }
    Ok(out)
}

/// Place a verified copy of `source` at `destination` (never overwrites). Returns the final path.
fn place_file(source: &Path, destination: &Path, cancel: &AtomicBool) -> Result<(PathBuf, String, bool)> {
    let source_hash = hash_file(source, cancel)?;
    let mut destination = destination.to_path_buf();
    if destination.exists() {
        if destination.is_file() && hash_file(&destination, cancel)? == source_hash {
            return Ok((destination, source_hash, true)); // identical copy already in place
        }
        destination = unique(&destination);
    }
    if let Some(parent) = destination.parent() { std::fs::create_dir_all(parent)?; }
    if std::fs::hard_link(source, &destination).is_err() {
        let temp = destination.with_extension(format!("{}.partial", uuid::Uuid::new_v4().simple()));
        let result = (|| -> Result<()> {
            let mut input = std::fs::File::open(source)?;
            let mut output = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
            let mut buffer = vec![0u8; 1 << 20];
            loop {
                cancelled(cancel)?;
                let n = input.read(&mut buffer)?;
                if n == 0 { break; }
                output.write_all(&buffer[..n])?;
            }
            output.sync_all()?;
            drop(output);
            if hash_file(&temp, cancel)? != source_hash { bail!("Hash bản sao không khớp; giữ nguyên nguồn."); }
            if destination.exists() { bail!("Đích vừa được tạo bởi tiến trình khác."); }
            std::fs::rename(&temp, &destination)?;
            Ok(())
        })();
        if let Err(error) = result { let _ = std::fs::remove_file(&temp); return Err(error); }
    }
    if hash_file(&destination, cancel)? != source_hash {
        let _ = std::fs::remove_file(&destination);
        bail!("Hash đích không hợp lệ; giữ nguyên nguồn.");
    }
    Ok((destination, source_hash, false))
}

fn root_key_for(store: &Store, item: &Value, path: &Path) -> &'static str {
    match kind_of(store, &text(item, "Id")) {
        Kind::Addin => "AddinRoot",
        Kind::Driver => "DriverRoot",
        Kind::Software => {
            let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            if ["zip", "7z", "rar"].contains(&ext.as_str()) { "ArchiveRoot" } else { "SetupRoot" }
        }
    }
}

#[derive(serde::Serialize)]
pub struct Report {
    pub succeeded: usize,
    pub skipped: usize,
    pub errors: Vec<String>,
}

/// Move the main file/folder of each item into the configured storage.
pub fn arrange(shared: &Arc<Mutex<Store>>, ids: &[String], progress: Progress, cancel: &AtomicBool) -> Result<Report> {
    let mut report = Report { succeeded: 0, skipped: 0, errors: Vec::new() };
    {
        let store = shared.lock().unwrap_or_else(|e| e.into_inner());
        crate::store::atomic_write(&store.base.join("Backup").join("before-arrange.json"), &store.manifest)?;
    }
    for (index, id) in ids.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) { report.errors.push("Đã hủy.".into()); break; }
        let (item, source, base, kind) = {
            let store = shared.lock().unwrap_or_else(|e| e.into_inner());
            let Some(item) = store.find(id) else { continue };
            let source = match store.resolve_entry(&item) { Ok(p) => p, Err(e) => { report.errors.push(format!("{}: {e}", name_of(&item))); continue; } };
            let kind = kind_of(&store, id);
            (item, source, store.base.clone(), kind)
        };
        progress(&format!("Đang xử lý {}", name_of(&item)), Some(index as f32 / ids.len().max(1) as f32));
        let result = (|| -> Result<bool> {
            if !source.exists() { bail!("Thiếu file: {}", source.display()); }
            if source.is_dir() && within(&source, &base) { bail!("Không thể Arrange thư mục chứa chính ứng dụng."); }
            let (key, destination) = {
                let store = shared.lock().unwrap_or_else(|e| e.into_inner());
                let key = root_key_for(&store, &item, &source);
                let mut dest = store.root_path(key).join(segment(&group_of(&item, kind)));
                if kind != Kind::Addin { dest = dest.join(segment(&name_of(&item))); }
                (key, dest.join(source.file_name().unwrap_or_default()))
            };
            if crate::paths::normalize(&source) == crate::paths::normalize(&destination) { return Ok(false); }
            let directory = source.is_dir();
            let (final_path, skipped, fingerprints) = if directory {
                let (path, prints) = place_directory(&source, &destination, cancel)?;
                (path, false, prints)
            } else {
                let (path, hash, same) = place_file(&source, &destination, cancel)?;
                (path, same, vec![(source.clone(), PathBuf::new(), hash)])
            };
            // Commit metadata first; only then remove the verified source.
            {
                let mut store = shared.lock().unwrap_or_else(|e| e.into_inner());
                let root = store.root_path(key);
                let relative = final_path.strip_prefix(&root).map(Path::to_path_buf).unwrap_or(final_path.clone());
                let entry = store.find_mut(id).ok_or_else(|| anyhow!("Mục đã bị xóa trong lúc Arrange."))?;
                let field = if directory { "ReferenceFolderName" } else { "FileName" };
                entry[field] = json!(relative.display().to_string());
                entry[format!("{field}Root").as_str()] = json!(key);
                if let Some(object) = entry.as_object_mut() { object.remove("SourcePath"); }
                store.save_manifest()?;
            }
            for (file, relative, hash) in &fingerprints {
                let copy = if directory { final_path.join(relative) } else { final_path.clone() };
                if hash_file(file, cancel)? != *hash || hash_file(&copy, cancel)? != *hash {
                    bail!("Nguồn hoặc đích thay đổi sau khi lưu; giữ file: {}", file.display());
                }
                std::fs::remove_file(file)?;
            }
            if directory {
                for entry in walkdir::WalkDir::new(&source).contents_first(true).into_iter().filter_map(|e| e.ok()) {
                    if entry.file_type().is_dir() { let _ = std::fs::remove_dir(entry.path()); }
                }
            }
            Ok(skipped)
        })();
        match result {
            Ok(true) => report.skipped += 1,
            Ok(false) => report.succeeded += 1,
            Err(error) => report.errors.push(format!("{}: {error}", name_of(&item))),
        }
    }
    Ok(report)
}

/// Copy a folder into a staging folder next to the destination, verify every hash, then publish.
type Fingerprint = (PathBuf, PathBuf, String);
fn place_directory(source: &Path, destination: &Path, cancel: &AtomicBool) -> Result<(PathBuf, Vec<Fingerprint>)> {
    let files = files_in(source)?;
    let mut prints = Vec::new();
    for file in &files {
        cancelled(cancel)?;
        prints.push((file.clone(), file.strip_prefix(source)?.to_path_buf(), hash_file(file, cancel)?));
    }
    let mut destination = destination.to_path_buf();
    if destination.exists() { destination = unique(&destination); }
    let parent = destination.parent().ok_or_else(|| anyhow!("Đích không hợp lệ."))?;
    std::fs::create_dir_all(parent)?;
    let staging = parent.join(format!(".arrange-{}", uuid::Uuid::new_v4().simple()));
    let result = (|| -> Result<()> {
        for entry in walkdir::WalkDir::new(source).follow_links(false) {
            let entry = entry?;
            if entry.file_type().is_dir() { std::fs::create_dir_all(staging.join(entry.path().strip_prefix(source)?))?; }
        }
        for (file, relative, hash) in &prints {
            cancelled(cancel)?;
            let target = staging.join(relative);
            if std::fs::hard_link(file, &target).is_err() { std::fs::copy(file, &target)?; }
            if hash_file(&target, cancel)? != *hash { bail!("File nguồn thay đổi: {}", file.display()); }
        }
        if destination.exists() { bail!("Đích vừa được tạo bởi tiến trình khác."); }
        std::fs::rename(&staging, &destination)?;
        Ok(())
    })();
    if let Err(error) = result { let _ = std::fs::remove_dir_all(&staging); return Err(error); }
    Ok((destination, prints))
}

// ---------- verify ----------
#[derive(serde::Serialize)]
pub struct VerifyRow { pub name: String, pub status: &'static str, pub path: String }

pub fn verify(store: &Store) -> (usize, Vec<VerifyRow>) {
    let mut rows = Vec::new();
    let mut checked = 0;
    for item in store.all_items() {
        checked += 1;
        match store.resolve_entry(&item) {
            Err(error) => rows.push(VerifyRow { name: name_of(&item), status: "Lỗi đường dẫn", path: error.to_string() }),
            Ok(path) => match std::fs::metadata(&path) {
                Err(_) => rows.push(VerifyRow { name: name_of(&item), status: "Thiếu", path: path.display().to_string() }),
                Ok(meta) if meta.is_file() && number(&item, "Size") > 0 && meta.len() != number(&item, "Size") =>
                    rows.push(VerifyRow { name: name_of(&item), status: "Khác dung lượng", path: path.display().to_string() }),
                _ => {}
            },
        }
        for resource in item.get("Resources").and_then(Value::as_array).cloned().unwrap_or_default() {
            checked += 1;
            let base = { let b = text(&resource, "PathBase"); if b.is_empty() { "App".to_string() } else { b } };
            let path = store.resolve_resource(&text(&resource, "Path"), &base);
            if !path.exists() { rows.push(VerifyRow { name: format!("{} · tài nguyên", name_of(&item)), status: "Thiếu", path: path.display().to_string() }); }
        }
    }
    (checked, rows)
}

// ---------- portable backup ----------
fn zip_name(path: &Path) -> String { path.to_string_lossy().replace('\\', "/") }

pub fn backup(store: &Store, output: &Path, progress: Progress, cancel: &AtomicBool) -> Result<String> {
    if output.exists() { bail!("Tên backup đã tồn tại. Hãy chọn tên khác."); }
    let executable = std::env::current_exe()?;
    let mut manifest = store.manifest.clone();
    let mut entries: Vec<(PathBuf, String)> = vec![(executable, "Software Auto Installer.exe".into())];
    let mut missing = Vec::new();
    for list in ["Apps", "Addins"] {
        let Some(items) = manifest.get_mut(list).and_then(Value::as_array_mut) else { continue };
        for item in items.iter_mut() {
            let id = segment(&text(item, "Id"));
            if let Ok(source) = store.resolve_entry(item) {
                let key = root_key_for(store, item, &source);
                let dir = ROOTS.iter().find(|(k, _)| *k == key).map(|(_, d)| *d).unwrap_or("Software");
                let relative = PathBuf::from(&id).join(source.file_name().unwrap_or_default());
                let target = PathBuf::from("Data").join(dir).join(&relative);
                if !source.exists() { missing.push(source.display().to_string()); }
                else if source.is_dir() { for file in files_in(&source)? { let rel = file.strip_prefix(&source)?.to_path_buf(); entries.push((file, zip_name(&target.join(rel)))); } }
                else { entries.push((source.clone(), zip_name(&target))); }
                let field = if source.is_dir() { "ReferenceFolderName" } else { "FileName" };
                item[field] = json!(relative.display().to_string());
                item[format!("{field}Root").as_str()] = json!(key);
                if let Some(object) = item.as_object_mut() { object.remove("SourcePath"); }
            }
            // Khóa license không đi theo file backup (DPAPI chỉ giải mã được trên máy/tài khoản này).
            for holder in ["WorkflowV19", "Workflow"] {
                if let Some(w) = item.get_mut(holder).and_then(Value::as_object_mut) { w.remove("KeyText"); }
            }
            if let Some(resources) = item.get_mut("Resources").and_then(Value::as_array_mut) {
                for resource in resources.iter_mut() {
                    let base = { let b = text(resource, "PathBase"); if b.is_empty() { "App".to_string() } else { b } };
                    let source = store.resolve_resource(&text(resource, "Path"), &base);
                    let folder = if text(resource, "Kind") == "Key" { "Keys" } else { "Addins" };
                    let target = PathBuf::from("Data").join(folder).join(&id).join("Resources").join(segment(&text(resource, "Id"))).join(source.file_name().unwrap_or_default());
                    if !source.exists() { missing.push(source.display().to_string()); continue; }
                    if source.is_dir() { for file in files_in(&source)? { let rel = file.strip_prefix(&source)?.to_path_buf(); entries.push((file, zip_name(&target.join(rel)))); } }
                    else { entries.push((source.clone(), zip_name(&target))); }
                    resource["Path"] = json!(target.display().to_string());
                    resource["PathBase"] = json!("App");
                }
            }
        }
    }
    let mut settings = store.settings.clone();
    for (key, dir) in ROOTS { settings[key] = json!(format!("Data\\{dir}")); }

    if let Some(parent) = output.parent() { std::fs::create_dir_all(parent)?; }
    let temp = output.with_extension(format!("{}.partial", uuid::Uuid::new_v4().simple()));
    let result = (|| -> Result<()> {
        let file = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).large_file(true);
        let mut files_meta = Vec::new();
        let mut buffer = vec![0u8; 1 << 20];
        for (index, (source, name)) in entries.iter().enumerate() {
            cancelled(cancel)?;
            progress(&format!("Đang nén {name}"), Some(index as f32 / entries.len().max(1) as f32));
            zip.start_file(name.as_str(), options)?;
            let mut input = std::fs::File::open(source)?;
            let mut hasher = Sha256::new();
            let mut size = 0u64;
            loop {
                cancelled(cancel)?;
                let n = input.read(&mut buffer)?;
                if n == 0 { break; }
                hasher.update(&buffer[..n]);
                zip.write_all(&buffer[..n])?;
                size += n as u64;
            }
            files_meta.push(json!({ "path": name, "size": size, "sha256": hex::encode(hasher.finalize()) }));
        }
        for (name, value) in [("Data/manifest.json", &manifest), ("Settings/settings.json", &settings)] {
            let bytes = serde_json::to_vec_pretty(value)?;
            zip.start_file(name, options)?;
            zip.write_all(&bytes)?;
            files_meta.push(json!({ "path": name, "size": bytes.len(), "sha256": hex::encode(Sha256::digest(&bytes)) }));
        }
        let meta = json!({ "version": 1, "appVersion": env!("CARGO_PKG_VERSION"), "created": crate::model::now_iso(), "files": files_meta, "missing": missing });
        zip.start_file("backup-manifest.json", options)?;
        zip.write_all(&serde_json::to_vec_pretty(&meta)?)?;
        zip.finish()?;
        progress("Đang kiểm tra lại backup…", Some(0.99));
        validate_zip(&temp, None, cancel)?;
        if output.exists() { bail!("Tên backup vừa được tạo bởi tiến trình khác."); }
        std::fs::rename(&temp, output)?;
        Ok(())
    })();
    if let Err(error) = result { let _ = std::fs::remove_file(&temp); return Err(error); }
    Ok(if missing.is_empty() { format!("Đã backup {} file vào {}", entries.len(), output.display()) }
       else { format!("Đã backup {} file · THIẾU {} file (backup chưa đầy đủ): {}", entries.len(), missing.len(), missing.join("; ")) })
}

/// Check every entry against backup-manifest.json; optionally extract into `destination`.
pub fn validate_zip(file: &Path, destination: Option<&Path>, cancel: &AtomicBool) -> Result<()> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(file)?)?;
    let meta: Value = {
        let mut entry = archive.by_name("backup-manifest.json").map_err(|_| anyhow!("Không có backup-manifest hợp lệ."))?;
        let mut text = String::new();
        entry.read_to_string(&mut text)?;
        serde_json::from_str(&text)?
    };
    let expected: Vec<(String, u64, String)> = meta.get("files").and_then(Value::as_array).ok_or_else(|| anyhow!("backup-manifest thiếu danh sách file."))?
        .iter().map(|f| (text(f, "path"), number(f, "size"), text(f, "sha256"))).collect();
    // Backup cũ (trước khi sửa chính tả tên app) đặt exe là "Sofware Auto Installer.exe": vẫn chấp nhận.
    if !expected.iter().any(|(p, _, _)| p == "Software Auto Installer.exe" || p == "Sofware Auto Installer.exe") { bail!("Backup thiếu Software Auto Installer.exe."); }
    for required in ["Data/manifest.json", "Settings/settings.json"] {
        if !expected.iter().any(|(p, _, _)| p == required) { bail!("Backup thiếu {required}."); }
    }
    if archive.len() != expected.len() + 1 { bail!("Có file không được kê khai trong backup."); }
    let mut buffer = vec![0u8; 1 << 20];
    for (name, size, sha) in &expected {
        cancelled(cancel)?;
        let mut entry = archive.by_name(name).map_err(|_| anyhow!("Backup thiếu {name}"))?;
        let safe = entry.enclosed_name().ok_or_else(|| anyhow!("Đường dẫn ZIP không an toàn: {name}"))?;
        let mut output = match destination {
            Some(root) => {
                let target = root.join(&safe);
                if !within(root, &target) { bail!("ZIP vượt thư mục đích."); }
                if let Some(parent) = target.parent() { std::fs::create_dir_all(parent)?; }
                Some(std::fs::OpenOptions::new().write(true).create_new(true).open(target)?)
            }
            None => None,
        };
        let mut hasher = Sha256::new();
        let mut total = 0u64;
        loop {
            let n = entry.read(&mut buffer)?;
            if n == 0 { break; }
            hasher.update(&buffer[..n]);
            total += n as u64;
            // Dừng ngay khi vượt dung lượng đã kê khai (ZIP hỏng/giả mạo), không giải nén tiếp ra đĩa.
            if total > *size { bail!("Hash hoặc danh mục backup sai: {name}"); }
            if let Some(out) = output.as_mut() { out.write_all(&buffer[..n])?; }
        }
        if total != *size || hex::encode(hasher.finalize()) != *sha { bail!("Hash hoặc danh mục backup sai: {name}"); }
    }
    Ok(())
}

pub fn restore(file: &Path, parent: &Path, progress: Progress, cancel: &AtomicBool) -> Result<PathBuf> {
    std::fs::create_dir_all(parent)?;
    let staging = parent.join(format!(".sai-restore-{}", uuid::Uuid::new_v4().simple()));
    let destination = parent.join(format!("Software-Restored-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
    std::fs::create_dir(&staging)?;
    let result = (|| -> Result<()> {
        progress("Đang kiểm tra và giải nén backup…", None);
        validate_zip(file, Some(&staging), cancel)?;
        let manifest = read_json(&staging.join("Data").join("manifest.json"))?.ok_or_else(|| anyhow!("Database restore không hợp lệ."))?;
        if !manifest.get("Apps").map(Value::is_array).unwrap_or(false) { bail!("Database restore không hợp lệ."); }
        std::fs::rename(&staging, &destination)?;
        Ok(())
    })();
    if let Err(error) = result { let _ = std::fs::remove_dir_all(&staging); return Err(error); }
    Ok(destination)
}

#[cfg(test)]
mod backup_tests {
    use super::*;
    use std::io::Write;

    fn make_zip(exe_name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("sai-zip-{}.zip", uuid::Uuid::new_v4().simple()));
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        let mut meta = Vec::new();
        for (name, body) in [(exe_name, "exe"), ("Data/manifest.json", "{}"), ("Settings/settings.json", "{}")] {
            zip.start_file(name, options).unwrap();
            zip.write_all(body.as_bytes()).unwrap();
            meta.push(json!({ "path": name, "size": body.len(), "sha256": hex::encode(Sha256::digest(body.as_bytes())) }));
        }
        zip.start_file("backup-manifest.json", options).unwrap();
        zip.write_all(json!({ "version": 1, "files": meta }).to_string().as_bytes()).unwrap();
        zip.finish().unwrap();
        path
    }

    #[test]
    fn accepts_new_and_legacy_exe_name_but_requires_one() {
        let cancel = AtomicBool::new(false);
        for name in ["Software Auto Installer.exe", "Sofware Auto Installer.exe"] {
            let zip = make_zip(name);
            assert!(validate_zip(&zip, None, &cancel).is_ok(), "{name}");
            let _ = std::fs::remove_file(zip);
        }
        let zip = make_zip("Other.exe");
        assert!(validate_zip(&zip, None, &cancel).is_err());
        let _ = std::fs::remove_file(zip);
    }
}
