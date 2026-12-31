//! Helpers that interpret manifest items the same way v19/v20 did.
use crate::store::{text, Store};
use serde_json::Value;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Software,
    Driver,
    Addin,
}

impl Kind {
    pub fn parse(value: &str) -> Kind {
        match value { "driver" | "drv" => Kind::Driver, "addin" => Kind::Addin, _ => Kind::Software }
    }
    pub fn code(self) -> &'static str {
        match self { Kind::Software => "software", Kind::Driver => "driver", Kind::Addin => "addin" }
    }
    pub fn group_field(self) -> &'static str {
        match self {
            Kind::Software => "GroupName",
            Kind::Driver => "DriverCategory",
            Kind::Addin => "Category",
        }
    }
    pub fn group_collection(self) -> &'static str {
        match self {
            Kind::Software => "Groups",
            Kind::Driver => "DriverCategories",
            Kind::Addin => "AddinCategories",
        }
    }
}

pub fn is_driver(item: &Value) -> bool {
    matches!(text(item, "AssetRoot").as_str(), "Drivers" | "PrinterDrivers") || text(item, "GroupName") == "Driver"
}

pub fn name_of(item: &Value) -> String {
    for key in ["DisplayName", "Name", "Original"] {
        let value = text(item, key);
        if !value.is_empty() { return value; }
    }
    "Ứng dụng".into()
}

pub fn mode_of(item: &Value) -> String {
    let mode = text(item, "WorkflowMode");
    if !mode.is_empty() { return mode; }
    if let Some(workflow) = item.get("Workflow") {
        let mode = text(workflow, "WorkflowMode");
        if !mode.is_empty() { return mode; }
    }
    if item.get("AutomationEnabled").and_then(Value::as_bool).unwrap_or(false) { "Auto".into() } else { "Manual".into() }
}

pub fn group_of(item: &Value, kind: Kind) -> String {
    let value = text(item, kind.group_field());
    if !value.is_empty() { value } else if kind == Kind::Software { "General".into() } else { "Chưa phân loại".into() }
}

/// Workflow settings merged from the legacy `Workflow` and the v19 `WorkflowV19` objects.
pub fn workflow_of(item: &Value) -> serde_json::Map<String, Value> {
    let mut merged = serde_json::Map::new();
    for key in ["Workflow", "WorkflowV19"] {
        if let Some(Value::Object(map)) = item.get(key) {
            for (k, v) in map { merged.insert(k.clone(), v.clone()); }
        }
    }
    merged
}

pub fn wf_text(workflow: &serde_json::Map<String, Value>, key: &str) -> String {
    workflow.get(key).map(|v| match v { Value::String(s) => s.clone(), Value::Null => String::new(), other => other.to_string() }).unwrap_or_default()
}

pub fn items_of(store: &Store, kind: Kind) -> Vec<Value> {
    match kind {
        Kind::Addin => store.list("Addins"),
        Kind::Driver => store.list("Apps").into_iter().filter(is_driver).collect(),
        Kind::Software => store.list("Apps").into_iter().filter(|item| !is_driver(item)).collect(),
    }
}

pub fn kind_of(store: &Store, id: &str) -> Kind {
    if store.list("Addins").iter().any(|item| text(item, "Id") == id) { return Kind::Addin; }
    match store.find(id) { Some(item) if is_driver(&item) => Kind::Driver, _ => Kind::Software }
}

/// File font, hoặc thư mục chứa font mà không có bộ cài nào: "cài" bằng cách chép vào Fonts của Windows.
pub fn is_font_source(path: &std::path::Path) -> bool {
    let ext = |p: &std::path::Path| p.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
    let is_font = |p: &std::path::Path| matches!(ext(p).as_str(), "ttf" | "otf" | "ttc");
    if path.is_file() { return is_font(path); }
    let mut found = false;
    for entry in walkdir::WalkDir::new(path).into_iter().flatten().filter(|e| e.file_type().is_file()) {
        if matches!(ext(entry.path()).as_str(), "exe" | "msi" | "msix" | "appx" | "msixbundle" | "appxbundle" | "bat" | "cmd") { return false; }
        found |= is_font(entry.path());
    }
    found
}

pub fn installable(item: &Value, kind: Kind) -> bool {
    let k = text(item, "Kind").to_uppercase();
    // "PORTABLE_ZIP": ZIP portable thêm từ bản 19 (giải nén vào thư mục đích, tạo shortcut).
    matches!(k.as_str(), "EXE" | "MSI" | "MSIX" | "APPX" | "MSIXBUNDLE" | "APPXBUNDLE" | "ZIP" | "PORTABLE_ZIP")
        || (kind == Kind::Driver && matches!(k.as_str(), "INF" | "REFERENCE_FOLDER"))
}

pub fn human_size(bytes: u64) -> String {
    let n = bytes as f64;
    if n >= 1_099_511_627_776.0 { format!("{:.2} TB", n / 1_099_511_627_776.0) }
    else if n >= 1_073_741_824.0 { format!("{:.2} GB", n / 1_073_741_824.0) }
    else if n >= 1_048_576.0 { format!("{:.1} MB", n / 1_048_576.0) }
    else { format!("{} KB", (n / 1024.0).ceil() as u64) }
}

pub fn ago(iso: &str) -> String {
    let Ok(time) = chrono::DateTime::parse_from_rfc3339(iso) else { return "—".into() };
    let seconds = (chrono::Utc::now() - time.with_timezone(&chrono::Utc)).num_seconds().max(0);
    match seconds {
        0..=59 => "vừa xong".into(),
        60..=3599 => format!("{} phút trước", seconds / 60),
        3600..=86399 => format!("{} giờ trước", seconds / 3600),
        _ => format!("{} ngày trước", seconds / 86400),
    }
}

pub fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339()
}

#[cfg(test)]
mod font_tests {
    use super::*;

    #[test]
    fn a_folder_of_fonts_is_a_font_source_but_an_installer_folder_is_not() {
        let dir = std::env::temp_dir().join(format!("sai-font-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        assert!(!is_font_source(&dir));
        std::fs::write(dir.join("sub").join("A.TTF"), "x").unwrap();
        assert!(is_font_source(&dir) && is_font_source(&dir.join("sub").join("A.TTF")));
        std::fs::write(dir.join("setup.exe"), "x").unwrap();
        assert!(!is_font_source(&dir) && !is_font_source(&dir.join("setup.exe")));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
