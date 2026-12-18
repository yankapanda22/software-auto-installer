//! Metadata storage, compatible with the AutoAppPack manifest of v18/v19/v20.
//! The manifest is kept as a `serde_json::Value` so unknown/legacy fields survive.
use crate::paths::within;
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

pub const ROOTS: [(&str, &str); 5] = [
    ("SetupRoot", "Software"),
    ("ArchiveRoot", "Archives"),
    ("KeyRoot", "Keys"),
    ("AddinRoot", "Addins"),
    ("DriverRoot", "Drivers"),
];

pub fn empty_manifest() -> Value {
    json!({
        "Format": "AutoAppPack", "Version": 21, "Apps": [], "Addins": [],
        "Groups": ["General"], "DriverCategories": ["Chưa phân loại"], "AddinCategories": ["Chưa phân loại"],
        "Printers": [], "NetworkProfiles": [], "Presets": []
    })
}

pub fn read_json(path: &Path) -> Result<Option<Value>> {
    match std::fs::read(path) {
        Ok(bytes) => {
            let text = String::from_utf8_lossy(&bytes);
            let text = text.trim_start_matches('\u{feff}');
            let value = serde_json::from_str(text)
                .with_context(|| format!("Không đọc được {}. Dữ liệu chưa bị thay đổi.", path.display()))?;
            Ok(Some(value))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(anyhow!("Không đọc được {}: {error}", path.display())),
    }
}

/// Write to a unique temp file, flush to disk, then rename over the target.
pub fn atomic_write(path: &Path, value: &Value) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4().simple()));
    let body = serde_json::to_vec_pretty(value)?;
    {
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
        file.write_all(&body)?;
        file.sync_all()?;
    }
    if let Err(error) = std::fs::rename(&temp, path) {
        let _ = std::fs::remove_file(&temp);
        return Err(error.into());
    }
    Ok(())
}

pub fn text(value: &Value, key: &str) -> String {
    match value.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

pub fn number(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f.max(0.0) as u64)).or_else(|| v.as_str().and_then(|s| s.parse().ok()))).unwrap_or(0)
}

pub fn flag(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

#[derive(Clone)]
pub struct Store {
    pub base: PathBuf,
    pub manifest: Value,
    pub settings: Value,
}

impl Store {
    pub fn manifest_path(base: &Path) -> PathBuf { base.join("Data").join("manifest.json") }
    pub fn settings_path(base: &Path) -> PathBuf { base.join("Settings").join("settings.json") }

    pub fn load(base: &Path) -> Result<Self> {
        let manifest_path = Self::manifest_path(base);
        let settings_path = Self::settings_path(base);
        let saved_manifest = read_json(&manifest_path)?;
        let saved_settings = read_json(&settings_path)?;
        let mut manifest = saved_manifest.clone().unwrap_or_else(empty_manifest);
        if !manifest.get("Apps").map(Value::is_array).unwrap_or(false) {
            bail!("Manifest không đúng cấu trúc. Kiểm tra Data/manifest.json.");
        }
        let object = manifest.as_object_mut().ok_or_else(|| anyhow!("Manifest không phải object."))?;
        object.entry("Addins").or_insert_with(|| json!([]));
        object.entry("Presets").or_insert_with(|| json!([]));
        let settings = match saved_settings.clone() {
            Some(Value::Object(map)) => Value::Object(map),
            Some(_) => bail!("Cấu hình không đúng cấu trúc. Kiểm tra Settings/settings.json."),
            None => {
                let mut map = Map::new();
                for (key, dir) in ROOTS {
                    map.insert(key.into(), Value::String(format!("Data\\{dir}")));
                }
                Value::Object(map)
            }
        };
        if saved_manifest.is_none() { atomic_write(&manifest_path, &manifest)?; }
        if saved_settings.is_none() { atomic_write(&settings_path, &settings)?; }
        Ok(Self { base: base.to_path_buf(), manifest, settings })
    }

    /// Persist the manifest, keeping the previous version in Backup/.
    pub fn save_manifest(&mut self) -> Result<()> {
        let path = Self::manifest_path(&self.base);
        if let Some(previous) = read_json(&path)? {
            atomic_write(&self.base.join("Backup").join("metadata-before-save.json"), &previous)?;
        }
        if let Some(object) = self.manifest.as_object_mut() {
            object.insert("Updated".into(), Value::String(chrono::Utc::now().to_rfc3339()));
        }
        atomic_write(&path, &self.manifest)
    }

    pub fn save_settings(&self) -> Result<()> {
        atomic_write(&Self::settings_path(&self.base), &self.settings)
    }

    pub fn list(&self, name: &str) -> Vec<Value> {
        self.manifest.get(name).and_then(Value::as_array).cloned().unwrap_or_default()
    }

    pub fn list_mut(&mut self, name: &str) -> &mut Vec<Value> {
        let object = self.manifest.as_object_mut().expect("manifest object");
        object.entry(name.to_string()).or_insert_with(|| json!([]));
        object.get_mut(name).and_then(Value::as_array_mut).expect("array")
    }

    pub fn all_items(&self) -> Vec<Value> {
        let mut items = self.list("Apps");
        items.extend(self.list("Addins"));
        items
    }

    pub fn find(&self, id: &str) -> Option<Value> {
        self.all_items().into_iter().find(|item| text(item, "Id") == id)
    }

    pub fn find_mut(&mut self, id: &str) -> Option<&mut Value> {
        // Find the list first, then borrow mutably once (avoids the NLL loop-return limitation).
        let object = self.manifest.as_object_mut()?;
        let list = ["Apps", "Addins"].into_iter().find(|list| {
            object.get(*list).and_then(Value::as_array).map(|items| items.iter().any(|item| text(item, "Id") == id)).unwrap_or(false)
        })?;
        object.get_mut(list)?.as_array_mut()?.iter_mut().find(|item| text(item, "Id") == id)
    }

    pub fn setting(&self, key: &str) -> String { text(&self.settings, key) }

    pub fn set_setting(&mut self, key: &str, value: Value) {
        if let Some(object) = self.settings.as_object_mut() {
            object.insert(key.into(), value);
        }
    }

    pub fn root_path(&self, key: &str) -> PathBuf {
        let configured = self.setting(key);
        let fallback = ROOTS.iter().find(|(k, _)| *k == key).map(|(_, d)| format!("Data\\{d}")).unwrap_or_else(|| "Data".into());
        let value = if configured.trim().is_empty() { fallback } else { configured };
        let path = PathBuf::from(&value);
        if path.is_absolute() { path } else { self.base.join(path) }
    }

    /// Absolute path of an item's file (or reference folder).
    pub fn resolve_entry(&self, item: &Value) -> Result<PathBuf> {
        self.resolve_field(item, "FileName")
    }

    pub fn resolve_field(&self, item: &Value, field: &str) -> Result<PathBuf> {
        if field == "FileName" {
            let source = text(item, "SourcePath");
            if !source.is_empty() { return Ok(PathBuf::from(source)); }
        }
        let mut value = text(item, field);
        if value.is_empty() && field == "FileName" { value = text(item, "ReferenceFolderName"); }
        if value.is_empty() { bail!("Mục chưa có đường dẫn."); }
        let path = PathBuf::from(&value);
        if path.is_absolute() { return Ok(path); }
        let explicit = text(item, &format!("{field}Root"));
        let key = if !explicit.is_empty() {
            explicit
        } else {
            match text(item, "AssetRoot").as_str() {
                "Drivers" | "PrinterDrivers" => "DriverRoot".into(),
                "Addins" => "AddinRoot".into(),
                _ => "SetupRoot".into(),
            }
        };
        let root = self.root_path(&key);
        let full = root.join(path);
        if !within(&root, &full) { bail!("Đường dẫn vượt ra ngoài kho: {value}"); }
        Ok(full)
    }

    /// Resolve a resource path stored relative to a root key or to the app folder ("App").
    pub fn resolve_resource(&self, value: &str, base_key: &str) -> PathBuf {
        let path = PathBuf::from(value);
        if path.is_absolute() || value.is_empty() { return path; }
        if base_key == "App" { return self.base.join(path); }
        let key = if ROOTS.iter().any(|(k, _)| *k == base_key) { base_key } else { "SetupRoot" };
        self.root_path(key).join(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_base(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sai-test-{tag}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn load_creates_files_and_roundtrips() {
        let base = temp_base("load");
        let mut store = Store::load(&base).unwrap();
        assert!(Store::manifest_path(&base).is_file() && Store::settings_path(&base).is_file());
        store.list_mut("Apps").push(json!({ "Id": "a1", "DisplayName": "Demo" }));
        store.save_manifest().unwrap();
        let again = Store::load(&base).unwrap();
        assert_eq!(again.list("Apps").len(), 1);
        assert!(again.find("a1").is_some() && again.find("nope").is_none());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn corrupt_manifest_is_not_overwritten() {
        let base = temp_base("corrupt");
        std::fs::create_dir_all(base.join("Data")).unwrap();
        std::fs::write(Store::manifest_path(&base), "{ not json").unwrap();
        assert!(Store::load(&base).is_err());
        assert_eq!(std::fs::read_to_string(Store::manifest_path(&base)).unwrap(), "{ not json");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn relative_entry_cannot_escape_root() {
        let base = temp_base("escape");
        let store = Store::load(&base).unwrap();
        let bad = json!({ "Id": "x", "FileName": "..\\..\\evil.exe" });
        assert!(store.resolve_entry(&bad).is_err());
        let good = json!({ "Id": "y", "FileName": "app\\setup.exe" });
        assert!(store.resolve_entry(&good).unwrap().starts_with(&base));
        let _ = std::fs::remove_dir_all(&base);
    }
}
