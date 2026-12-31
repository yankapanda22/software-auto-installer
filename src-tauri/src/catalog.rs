//! Library catalog: add/remove/classify, presets, installed-software matching, CSV export, re-linking.
use crate::model::{group_of, is_driver, items_of, mode_of, name_of, Kind};
use crate::store::{number, text, Store};
use anyhow::{bail, Result};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Bộ cài đọc được phiên bản từ chính file (.exe VersionInfo / .msi ProductVersion).
pub fn versionable(path: &Path) -> bool {
    path.extension().map(|e| matches!(e.to_string_lossy().to_lowercase().as_str(), "exe" | "msi")).unwrap_or(false)
}

/// Đọc phiên bản của nhiều bộ cài trong một lần gọi PowerShell. Khóa: đường dẫn chuẩn hóa → phiên bản (có thể rỗng).
/// Gọi NGOÀI khóa store (mất vài giây với nhiều file).
pub fn file_versions(paths: &[PathBuf]) -> HashMap<String, String> {
    let list: Vec<String> = paths.iter().filter(|p| versionable(p) && p.is_file()).map(|p| p.display().to_string()).collect();
    // Script đọc tối đa 500 đường dẫn mỗi lần: chia nhỏ để mục thứ 501 trở đi không bị bỏ sót mãi.
    let mut out = HashMap::new();
    for chunk in list.chunks(500) {
        for row in crate::winops::run_list("file.version", json!({ "paths": chunk })).unwrap_or_default() {
            out.insert(crate::paths::normalize(Path::new(&text(&row, "Path"))), text(&row, "Version"));
        }
    }
    out
}

pub fn add_entries(store: &mut Store, paths: &[PathBuf], kind: Kind, versions: &HashMap<String, String>) -> Result<usize> {
    if paths.is_empty() || paths.len() > 500 { bail!("Chọn 1–500 file/thư mục."); }
    let existing: Vec<String> = store.all_items().iter()
        .filter_map(|item| store.resolve_entry(item).ok())
        .map(|p| crate::paths::normalize(&p)).collect();
    let list_name = if kind == Kind::Addin { "Addins" } else { "Apps" };
    let mut added = 0;
    for path in paths {
        let meta = std::fs::symlink_metadata(path)?;
        if meta.file_type().is_symlink() { bail!("Không thêm symbolic link: {}", path.display()); }
        if existing.contains(&crate::paths::normalize(path)) { continue; }
        let dir = meta.is_dir();
        let file_name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let name = if dir { file_name.clone() } else { path.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default() };
        let full = path.to_string_lossy().to_string();
        let ext = path.extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_default();
        let probed = versions.get(&crate::paths::normalize(path));
        let mut item = json!({
            "Id": uuid::Uuid::new_v4().simple().to_string(),
            "DisplayName": name, "Name": name, "Original": file_name,
            "SourcePath": if dir { "".to_string() } else { full.clone() },
            "FileName": if dir { "".to_string() } else { full.clone() },
            "ReferenceFolderName": if dir { full.clone() } else { "".to_string() },
            "IsReferenceOnly": dir,
            "AssetRoot": match kind { Kind::Driver => "Drivers", Kind::Addin => "Addins", Kind::Software => "Packages" },
            "GroupName": if kind == Kind::Driver { "Driver" } else { "General" },
            "DriverCategory": "Chưa phân loại", "Category": "Chưa phân loại",
            "Kind": if dir { "REFERENCE_FOLDER".to_string() } else { ext },
            "Size": if dir { 0 } else { meta.len() },
            "WorkflowMode": "Manual",
            "AddedAt": crate::model::now_iso()
        });
        if let Some(version) = probed {
            item["VersionProbed"] = json!(true);
            if !version.is_empty() { item["PackageVersion"] = json!(version); item["VersionSource"] = json!("file"); }
        }
        store.list_mut(list_name).push(item);
        added += 1;
    }
    if added > 0 { store.save_manifest()?; }
    Ok(added)
}

pub fn remove(store: &mut Store, ids: &[String]) -> Result<()> {
    for list in ["Apps", "Addins"] {
        store.list_mut(list).retain(|item| !ids.contains(&text(item, "Id")));
    }
    for preset in store.list_mut("Presets").iter_mut() {
        if let Some(apps) = preset.get_mut("AppIds").and_then(Value::as_array_mut) {
            apps.retain(|id| !ids.iter().any(|x| Some(x.as_str()) == id.as_str()));
        }
    }
    store.save_manifest()
}

/// Bộ cài được phép xóa cùng mục: nằm trong kho và không mục nào khác dùng (kể cả file bên trong thư mục đó).
/// Trả (danh sách (id, đường dẫn, thư mục kho), tên các mục phải giữ file).
pub fn deletable(store: &Store, ids: &[String]) -> (Vec<(String, PathBuf, PathBuf)>, Vec<String>) {
    let items = store.all_items();
    let used: Vec<(String, PathBuf)> = items.iter().flat_map(|item| {
        let id = text(item, "Id");
        let mut paths: Vec<PathBuf> = store.resolve_entry(item).ok().into_iter().collect();
        for resource in item.get("Resources").and_then(Value::as_array).cloned().unwrap_or_default() {
            let base = text(&resource, "PathBase");
            paths.push(store.resolve_resource(&text(&resource, "Path"), if base.is_empty() { "App" } else { &base }));
        }
        paths.into_iter().map(move |p| (id.clone(), p))
    }).collect();
    let (mut files, mut kept) = (Vec::new(), Vec::new());
    for item in &items {
        let id = text(item, "Id");
        if !ids.contains(&id) { continue; }
        let Ok(path) = store.resolve_entry(item) else { continue };
        if !path.exists() { continue; }
        let root = crate::store::ROOTS.iter().map(|(key, _)| store.root_path(key))
            .find(|root| crate::paths::within(root, &path) && crate::paths::normalize(root) != crate::paths::normalize(&path));
        let shared = used.iter().any(|(other, p)| *other != id && (crate::paths::within(&path, p) || crate::paths::within(p, &path)));
        match root {
            Some(root) if !shared => files.push((id, path, root)),
            _ => kept.push(name_of(item)),
        }
    }
    (files, kept)
}

pub fn set_category(store: &mut Store, kind: Kind, ids: &[String], name: &str) -> Result<()> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 80 { bail!("Tên nhóm dài 1–80 ký tự."); }
    {
        let collection = store.list_mut(kind.group_collection());
        if !collection.iter().any(|v| v.as_str() == Some(name)) { collection.push(json!(name)); }
    }
    for id in ids {
        if let Some(item) = store.find_mut(id) {
            item[kind.group_field()] = json!(name);
        }
    }
    store.save_manifest()
}

pub fn groups(store: &Store, kind: Kind) -> Vec<String> {
    let mut names: Vec<String> = store.list(kind.group_collection()).iter().filter_map(|v| v.as_str().map(String::from)).collect();
    for item in items_of(store, kind) { names.push(group_of(&item, kind)); }
    names.sort_by_key(|s| s.to_lowercase());
    names.dedup();
    names
}

pub fn update_item(store: &mut Store, id: &str, display: &str, detect: &str, notes: &str) -> Result<()> {
    let display = display.trim();
    if display.is_empty() || display.chars().count() > 200 { bail!("Tên hiển thị dài 1–200 ký tự."); }
    let Some(item) = store.find_mut(id) else { bail!("Không tìm thấy mục.") };
    item["DisplayName"] = json!(display);
    item["DetectName"] = json!(detect.trim());
    item["Notes"] = json!(notes.chars().take(4000).collect::<String>());
    store.save_manifest()
}

pub fn save_preset(store: &mut Store, id: Option<&str>, name: &str, ids: &[String]) -> Result<()> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 80 { bail!("Tên bộ cài dài 1–80 ký tự."); }
    if ids.is_empty() || ids.len() > 200 { bail!("Bộ cài cần 1–200 ứng dụng."); }
    let presets = store.list_mut("Presets");
    if let Some(existing) = id.and_then(|id| presets.iter_mut().find(|p| text(p, "Id") == id)) {
        existing["Name"] = json!(name);
        existing["AppIds"] = json!(ids);
        existing["Updated"] = json!(crate::model::now_iso());
    } else {
        presets.push(json!({ "Id": uuid::Uuid::new_v4().to_string(), "Name": name, "AppIds": ids, "Created": crate::model::now_iso() }));
    }
    store.save_manifest()
}

pub fn remove_preset(store: &mut Store, id: &str) -> Result<()> {
    store.list_mut("Presets").retain(|p| text(p, "Id") != id);
    store.save_manifest()
}

pub fn preset_ids(preset: &Value) -> Vec<String> {
    preset.get("AppIds").and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default()
}

// ---------- installed software matching ----------
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Program {
    pub name: String,
    pub version: String,
    pub publisher: String,
    pub scope: String,
    pub size_kb: u64,
    pub key_path: String,
    pub can_uninstall: bool,
    pub has_quiet: bool,
    #[serde(skip)]
    key: String,
}

impl Program {
    /// App portable (giải nén từ ZIP) không ghi vào Registry: app tự nhận ra qua thư mục cài.
    pub fn portable(name: &str, version: &str, dir: &str) -> Program {
        Program { key: normalize_name(name), name: name.to_string(), version: version.to_string(), publisher: String::new(),
                  scope: "Portable".into(), size_kb: 0, key_path: dir.to_string(), can_uninstall: false, has_quiet: false }
    }

    pub fn from_value(value: &Value) -> Program {
        let name = text(value, "DisplayName");
        Program {
            key: normalize_name(&name),
            name,
            version: text(value, "DisplayVersion"),
            publisher: text(value, "Publisher"),
            scope: text(value, "Scope"),
            size_kb: number(value, "EstimatedSizeKB"),
            key_path: text(value, "KeyPath"),
            can_uninstall: value.get("CanUninstall").and_then(Value::as_bool).unwrap_or(false),
            has_quiet: value.get("HasQuietUninstall").and_then(Value::as_bool).unwrap_or(false),
        }
    }
}

const NOISE: &[&str] = &["setup", "installer", "install", "portable", "full", "final", "repack", "x64", "x86", "amd64", "win64", "win32", "64bit", "32bit", "offline", "online", "update", "multilingual", "vn", "en", "eng"];

pub fn normalize_name(value: &str) -> String {
    let lower = value.to_lowercase();
    let lower = ["exe", "msi", "msix", "appx", "zip"].iter().fold(lower, |acc, ext| acc.strip_suffix(&format!(".{ext}")).map(String::from).unwrap_or(acc));
    let mut folded = String::with_capacity(lower.len() + 4);
    let mut letters = 0;
    for c in lower.chars().map(fold_vietnamese).map(|c| if c.is_alphanumeric() { c } else { ' ' }) {
        // "icue5" → "icue 5", "office2019" → "office 2019" (chữ ≥3 ký tự rồi tới số).
        if c.is_ascii_digit() && letters >= 3 { folded.push(' '); }
        letters = if c.is_alphabetic() { letters + 1 } else { 0 };
        folded.push(c);
    }
    folded.split_whitespace()
        .filter(|word| !NOISE.contains(word))
        .filter(|word| !(word.chars().all(|c| c.is_ascii_digit()) || (word.starts_with('v') && word.len() > 1 && word[1..].chars().all(|c| c.is_ascii_digit()))))
        .collect::<Vec<_>>()
        .join(" ")
}

fn fold_vietnamese(c: char) -> char {
    const GROUPS: [(&str, char); 6] = [
        ("àáảãạăằắẳẵặâầấẩẫậ", 'a'), ("èéẻẽẹêềếểễệ", 'e'), ("ìíỉĩị", 'i'),
        ("òóỏõọôồốổỗộơờớởỡợ", 'o'), ("ùúủũụưừứửữự", 'u'), ("ỳýỷỹỵ", 'y'),
    ];
    if c == 'đ' { return 'd'; }
    GROUPS.iter().find(|(set, _)| set.contains(c)).map(|(_, base)| *base).unwrap_or(c)
}

/// Từ không mang nghĩa khi so tên gói với tên trong Windows ("Driver Nvidia PC" ~ "NVIDIA Graphics Driver").
const LOOSE: &[&str] = &["pc", "laptop", "notebook", "desktop", "for", "windows", "win", "the"];

/// (từ trong tên gói thư viện, đoạn tên Windows ghi trong Registry — đã bỏ khoảng trắng, chữ thường).
const ALIASES: &[(&str, &str)] = &[("polychrome", "asrrgbled"), ("asrock rgb", "asrrgbled")];

/// Từ cho thấy đây là thành phần phụ đi kèm (driver ảo, SDK, runtime…), không phải chính ứng dụng.
const COMPONENT: &[&str] = &["driver", "drivers", "vhid", "sdk", "runtime", "plugin", "plugins", "service", "services", "bus", "audio",
    "physx", "frameview", "redistributable", "redist", "helper", "updater", "framework", "module", "firmware", "sound", "usb", "hid", "device"];

/// Từ mô tả chung của thiết bị — không dùng để nhận ra sản phẩm.
const GENERIC: &[&str] = &["mouse", "keyboard", "fan", "fans", "aio", "mainboard", "motherboard", "gamepad", "controller", "rgb", "led",
    "light", "lighting", "headset", "printer", "driver", "drivers", "tem", "label", "cooler", "cooling", "gaming", "software", "app",
    "utility", "tool", "tools", "control", "center", "audio", "sound", "card", "chipset", "wifi", "bluetooth", "may", "series"];

fn is_distinctive(word: &str) -> bool {
    word.len() >= 4 && !GENERIC.contains(&word) && !COMPONENT.contains(&word) && !word.chars().all(|c| c.is_ascii_digit())
}

fn tokens(key: &str) -> Vec<&str> {
    key.split_whitespace().filter(|w| !LOOSE.contains(w)).collect()
}

/// Map item Id -> matching installed program.
pub fn match_installed(items: &[Value], programs: &[Program]) -> HashMap<String, Program> {
    let mut result = HashMap::new();
    let usable: Vec<&Program> = programs.iter().filter(|p| p.key.len() >= 3).collect();
    for item in items {
        let detect = text(item, "DetectName").trim().to_lowercase();
        let found = if !detect.is_empty() {
            usable.iter().find(|p| p.name.to_lowercase().contains(&detect)).copied()
        } else {
            // Tên hiển thị trước, rồi ProductName / DetectionNames (tên bộ cài thường khác tên Windows ghi).
            let mut names = vec![name_of(item), text(item, "ProductName")];
            if let Some(list) = item.get("DetectionNames").and_then(Value::as_array) {
                names.extend(list.iter().filter_map(|v| v.as_str().map(String::from)));
            }
            let mut keys: Vec<String> = names.iter().map(|n| normalize_name(n)).filter(|k| k.len() >= 3).collect();
            // Tên phụ chỉ còn một từ đầu của tên hiển thị (vd. "Adobe Installer" → "adobe") là tên hãng, không phải sản phẩm.
            if let Some(first) = keys.first().cloned() {
                keys.retain(|k| k.contains(' ') || !first.starts_with(&format!("{k} ")));
            }
            let Some(main) = keys.first().cloned() else { continue };
            // Từ có trong tên gói thì không bị coi là "thành phần lạ" (gói "Driver Nvidia PC" được phép khớp "... Graphics Driver").
            let driver = is_driver(item);
            // Tên Windows ghi khác hẳn tên gói (vd. Polychrome RGB cài ra "ASRRGBLED v2.0.190").
            let hay = names.join(" ").to_lowercase();
            if let Some((_, win)) = ALIASES.iter().find(|(pack, _)| hay.contains(pack)) {
                if let Some(p) = usable.iter().find(|p| p.key.replace(' ', "").contains(win)) {
                    result.insert(text(item, "Id"), (*p).clone());
                    continue;
                }
            }
            let item_words: Vec<&str> = keys.iter().flat_map(|k| k.split_whitespace()).collect();
            // Ứng viên từ mọi cách so; điểm = (số từ thành phần lạ, mức khớp, số từ) → nhỏ nhất thắng.
            // Nhờ vậy "Corsair iCUE" chọn app iCUE chứ không chọn "Corsair iCUE 5 VHID Drivers".
            usable.iter().filter_map(|p| {
                let tier = keys.iter().filter_map(|key| {
                    if &p.key == key { return Some(0); }
                    if p.key.starts_with(&format!("{key} ")) || key.starts_with(&format!("{} ", p.key)) { return Some(1); }
                    let want = tokens(key);
                    let have = tokens(&p.key);
                    if want.len() >= 2 && want.iter().all(|w| have.contains(w)) { return Some(3); }
                    if want.len() == 1 && want[0].len() >= 4 && have.contains(&want[0]) { return Some(3); }
                    // Driver: tên gói hay thêm từ mô tả ("TRCC AIO FAN", "HECATE Mouse") mà Windows không ghi
                    // → chỉ cần mọi từ đặc trưng (tên hãng/sản phẩm) có trong tên Windows.
                    if driver {
                        let marks: Vec<&&str> = want.iter().filter(|w| is_distinctive(w)).collect();
                        if !marks.is_empty() && marks.iter().all(|w| have.contains(*w) || p.key.replace(' ', "").contains(**w)) { return Some(4); }
                    }
                    None
                }).min()
                .or_else(|| if main.len() >= 5 && p.key.contains(&main) { Some(2) } else { None })?;
                let extra = p.key.split_whitespace().filter(|w| COMPONENT.contains(w) && !item_words.contains(w)).count();
                Some(((extra, tier, tokens(&p.key).len()), *p))
            }).min_by_key(|(score, _)| *score).map(|(_, p)| p)
        };
        if let Some(program) = found {
            result.insert(text(item, "Id"), program.clone());
        }
    }
    result
}

#[cfg(test)]
mod match_tests {
    use super::*;
    fn prog(name: &str) -> Program { Program::from_value(&serde_json::json!({ "DisplayName": name, "DisplayVersion": "1" })) }
    #[test]
    fn vendor_only_secondary_name_does_not_match_other_products() {
        // ProductName "Adobe Installer" chỉ còn "adobe": không được coi Acrobat là Illustrator.
        let programs = vec![prog("Adobe Acrobat (64-bit)"), prog("Adobe Genuine Service")];
        let item = serde_json::json!({ "Id": "x", "DisplayName": "Adobe Illustrator 2026", "ProductName": "Adobe Installer",
            "DetectionNames": ["Adobe Illustrator 2026", "Adobe Installer"] });
        assert!(match_installed(std::slice::from_ref(&item), &programs).is_empty());
        let installed = vec![prog("Adobe Acrobat (64-bit)"), prog("Adobe Illustrator 2026")];
        assert_eq!(match_installed(&[item], &installed).get("x").map(|p| p.name.as_str()), Some("Adobe Illustrator 2026"));
    }
    #[test]
    fn nvidia_driver_package() {
        let programs = vec![prog("NVIDIA HD Audio Driver 1.4.6.6"), prog("NVIDIA Graphics Driver 621.47"), prog("NVIDIA app 11.0.9.585")];
        let item = serde_json::json!({ "Id": "x", "DisplayName": "Driver Nvidia PC", "ProductName": "NVIDIA Package Launcher" });
        let map = match_installed(&[item], &programs);
        assert_eq!(map.get("x").map(|p| p.name.as_str()), Some("NVIDIA Graphics Driver 621.47"));
        let none = serde_json::json!({ "Id": "y", "DisplayName": "Zalo" });
        assert!(match_installed(&[none], &programs).is_empty());
    }
    #[test]
    fn driver_extra_words() {
        let programs = vec![prog("Thermalright TRCC 2.1.6"), prog("Edifier HECATE G4 Gaming Software"), prog("Logitech G HUB")];
        let trcc = serde_json::json!({ "Id": "t", "GroupName": "Driver", "DisplayName": "TRCC AIO FAN", "ProductName": "Setup" });
        let hec = serde_json::json!({ "Id": "h", "GroupName": "Driver", "DisplayName": "HECATE Mouse" });
        let fan = serde_json::json!({ "Id": "f", "GroupName": "Driver", "DisplayName": "RGB Mouse Fan" });
        let map = match_installed(&[trcc, hec, fan], &programs);
        assert_eq!(map.get("t").map(|p| p.name.as_str()), Some("Thermalright TRCC 2.1.6"));
        assert_eq!(map.get("h").map(|p| p.name.as_str()), Some("Edifier HECATE G4 Gaming Software"));
        assert!(!map.contains_key("f"));
    }
    #[test]
    fn icue_prefers_app_over_vhid_driver() {
        let item = serde_json::json!({ "Id": "i", "DisplayName": "Install iCUE", "ProductName": "Corsair iCUE", "DetectionNames": ["Install iCUE", "Corsair iCUE"] });
        for app in ["iCUE", "Corsair iCUE5 Software", "iCUE 5", "Corsair iCUE 5 Software"] {
            let programs = vec![prog("Corsair iCUE 5 VHID Drivers v3.1.108.25"), prog(app)];
            let map = match_installed(std::slice::from_ref(&item), &programs);
            assert_eq!(map.get("i").map(|p| p.name.as_str()), Some(app), "app name {app}");
        }
        // Chỉ có driver VHID thì vẫn coi là đã cài (còn hơn báo sai "Chưa cài").
        let only = vec![prog("Corsair iCUE 5 VHID Drivers v3.1.108.25")];
        assert!(match_installed(&[item], &only).contains_key("i"));
    }
}

// ---------- CSV ----------
fn csv_cell(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r', ';']) { format!("\"{}\"", value.replace('"', "\"\"")) } else { value.to_string() }
}

pub fn export_csv(store: &Store, installed: &HashMap<String, Program>, folder: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    let file = folder.join(format!("Software-Library-{}.csv", chrono::Local::now().format("%Y-%m-%d-%H%M%S")));
    let mut out = String::from("\u{feff}Loại,Tên,Nhóm,Chế độ,Định dạng,Dung lượng (byte),Đường dẫn,Đã cài,Phiên bản đã cài,Lần cài gần nhất\r\n");
    for kind in [Kind::Software, Kind::Driver, Kind::Addin] {
        for item in items_of(store, kind) {
            let path = store.resolve_entry(&item).map(|p| p.display().to_string()).unwrap_or_else(|e| e.to_string());
            let found = installed.get(&text(&item, "Id"));
            let last = item.get("LastInstall").map(|l| format!("{} {}", if l.get("ok").and_then(Value::as_bool) == Some(true) { "OK" } else { "Lỗi" }, text(l, "at"))).unwrap_or_default();
            let row = [
                match kind { Kind::Software => "Software", Kind::Driver => "Driver", Kind::Addin => "Add-in" }.to_string(),
                name_of(&item), group_of(&item, kind), mode_of(&item), text(&item, "Kind"), number(&item, "Size").to_string(), path,
                if found.is_some() { "Có".into() } else { String::new() }, found.map(|p| p.version.clone()).unwrap_or_default(), last,
            ];
            out.push_str(&row.iter().map(|c| csv_cell(c)).collect::<Vec<_>>().join(","));
            out.push_str("\r\n");
        }
    }
    std::fs::write(&file, out)?;
    Ok(file)
}

// ---------- re-link moved installers ----------
#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub struct MapResult {
    pub id: String,
    pub name: String,
    pub matched: Option<PathBuf>,
    pub candidates: usize,
}

/// Find files with the same name (and size when known) for entries whose file is missing.
pub fn map_scan(store: &Store, root: &Path) -> Vec<MapResult> {
    let mut pending: Vec<(Value, String)> = Vec::new();
    for item in store.all_items() {
        if item.get("IsReferenceOnly").and_then(Value::as_bool).unwrap_or(false) { continue; }
        let Ok(path) = store.resolve_entry(&item) else { continue };
        if path.exists() { continue; }
        let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        if !name.is_empty() { pending.push((item, name)); }
    }
    let mut found: HashMap<String, Vec<(PathBuf, u64)>> = HashMap::new();
    if !pending.is_empty() {
        let wanted: std::collections::HashSet<&String> = pending.iter().map(|(_, n)| n).collect();
        for entry in walkdir::WalkDir::new(root).follow_links(false).into_iter().filter_map(|e| e.ok()) {
            if !entry.file_type().is_file() { continue; }
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if wanted.contains(&name) {
                let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                found.entry(name).or_default().push((entry.into_path(), size));
            }
        }
    }
    pending.into_iter().map(|(item, name)| {
        let size = number(&item, "Size");
        let candidates: Vec<&(PathBuf, u64)> = found.get(&name).map(|v| v.iter().filter(|(_, s)| size == 0 || *s == size).collect()).unwrap_or_default();
        MapResult {
            id: text(&item, "Id"),
            name: name_of(&item),
            matched: if candidates.len() == 1 { Some(candidates[0].0.clone()) } else { None },
            candidates: candidates.len(),
        }
    }).collect()
}

pub fn map_apply(store: &mut Store, results: &[MapResult]) -> Result<usize> {
    let mut applied = 0;
    for row in results {
        let Some(path) = &row.matched else { continue };
        let Ok(meta) = std::fs::metadata(path) else { continue };
        if let Some(item) = store.find_mut(&row.id) {
            let full = path.display().to_string();
            item["SourcePath"] = json!(full);
            item["FileName"] = json!(full);
            item["Size"] = json!(meta.len());
            applied += 1;
        }
    }
    store.save_manifest()?;
    Ok(applied)
}

pub fn driver_target(store: &Store, item: &Value) -> Option<PathBuf> {
    if !is_driver(item) { return None; }
    let path = store.resolve_entry(item).ok()?;
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if path.is_dir() || ext == "inf" { Some(path) } else { None }
}

#[cfg(test)]
mod delete_tests {
    use super::*;

    #[test]
    fn only_unshared_files_inside_the_library_are_deleted() {
        let base = std::env::temp_dir().join(format!("sai-del-{}", uuid::Uuid::new_v4().simple()));
        let mut store = Store::load(&base).unwrap();
        let root = store.root_path("SetupRoot");
        for name in ["own/a.exe", "shared/b.exe", "Font/x.ttf"] {
            std::fs::create_dir_all(root.join(name).parent().unwrap()).unwrap();
            std::fs::write(root.join(name), "x").unwrap();
        }
        let outside = base.join("outside.exe");
        std::fs::write(&outside, "x").unwrap();
        for (id, file) in [("own", "own/a.exe"), ("s1", "shared/b.exe"), ("s2", "shared/b.exe"), ("group", "Font")] {
            store.list_mut("Apps").push(json!({ "Id": id, "DisplayName": id, "FileName": file }));
        }
        store.list_mut("Apps").push(json!({ "Id": "font", "DisplayName": "font", "FileName": "Font/x.ttf" }));
        store.list_mut("Apps").push(json!({ "Id": "out", "DisplayName": "out", "SourcePath": outside.display().to_string() }));
        let ids: Vec<String> = ["own", "s1", "group", "out"].iter().map(|s| s.to_string()).collect();
        let (files, kept) = deletable(&store, &ids);
        // "s1" dùng chung với "s2", "group" chứa file của "font", "out" nằm ngoài kho → giữ file.
        assert_eq!(files.iter().map(|f| f.0.as_str()).collect::<Vec<_>>(), vec!["own"]);
        assert_eq!(kept.len(), 3, "{kept:?}");
        std::fs::remove_dir_all(&base).unwrap();
    }
}
