//! Cập nhật phần mềm & driver.
//! Nguồn: Google (Chrome), Microsoft (Edge), Mozilla (Firefox), kho winget-pkgs (app khác),
//! NVIDIA (card màn hình), trang tải chính hãng (vendor), Windows Update (driver phần cứng khác).
//! Danh sách được dựng lại mỗi lần giao diện hỏi (`entries`), từ: danh mục cố định + nguồn tự thêm
//! + driver trên máy + kết quả kiểm tra (lưu trong `UpState.results` và Settings\update-cache.json).
use crate::model::{items_of, name_of, now_iso, Kind};
use crate::paths;
use crate::state::App;
use crate::store::{flag, text, Store};
use crate::upprogress::{self, Tracker, UpProgress};
use crate::winops;
use anyhow::{bail, Result};
use serde::Serialize;
use serde_json::{json, Value};
use std::cmp::Ordering;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

struct Known {
    name: &'static str,
    provider: &'static str,
    id: &'static str,
    keys: &'static [&'static str],
}

const fn k(name: &'static str, id: &'static str, keys: &'static [&'static str]) -> Known {
    Known { name, provider: "winget", id, keys }
}

/// Chỉ ứng dụng miễn phí / mã nguồn mở. Chrome, Edge, Firefox lấy trực tiếp từ nhà phát hành.
const CATALOG: &[Known] = &[
    Known { name: "Google Chrome", provider: "chrome", id: "Google.Chrome", keys: &["google chrome"] },
    Known { name: "Mozilla Firefox", provider: "firefox", id: "Mozilla.Firefox", keys: &["firefox"] },
    Known { name: "Microsoft Edge", provider: "edge", id: "Microsoft.Edge", keys: &["microsoft edge"] },
    k("Cốc Cốc", "CocCoc.CocCoc", &["cốc cốc", "coc coc", "coccoc"]),
    k("Brave", "Brave.Brave", &["brave"]),
    k("Opera", "Opera.Opera", &["opera"]),
    k("7-Zip", "7zip.7zip", &["7-zip", "7 zip", "7zip"]),
    k("VLC media player", "VideoLAN.VLC", &["vlc"]),
    k("PotPlayer", "Daum.PotPlayer", &["potplayer"]),
    k("K-Lite Codec Pack", "CodecGuide.K-LiteCodecPack.Standard", &["k-lite"]),
    k("Notepad++", "Notepad++.Notepad++", &["notepad++"]),
    k("Visual Studio Code", "Microsoft.VisualStudioCode", &["visual studio code", "vscode"]),
    k("Git", "Git.Git", &["git for windows", "git version"]),
    k("Node.js LTS", "OpenJS.NodeJS.LTS", &["node.js", "nodejs"]),
    k("UltraViewer", "DucFabulous.UltraViewer", &["ultraviewer", "ultra viewer"]),
    k("Zoom Workplace", "Zoom.Zoom", &["zoom"]),
    k("Telegram Desktop", "Telegram.TelegramDesktop", &["telegram"]),
    k("Discord", "Discord.Discord", &["discord"]),
    k("Foxit PDF Reader", "Foxit.FoxitReader", &["foxit"]),
    k("SumatraPDF", "SumatraPDF.SumatraPDF", &["sumatra"]),
    k("LibreOffice", "TheDocumentFoundation.LibreOffice", &["libreoffice"]),
    k("qBittorrent", "qBittorrent.qBittorrent", &["qbittorrent"]),
    k("Google Drive", "Google.GoogleDrive", &["google drive"]),
    k("OBS Studio", "OBSProject.OBSStudio", &["obs studio"]),
    k("ShareX", "ShareX.ShareX", &["sharex"]),
    k("Paint.NET", "dotPDN.PaintDotNet", &["paint.net"]),
    k("Everything", "voidtools.Everything", &["everything"]),
    k("PowerToys", "Microsoft.PowerToys", &["powertoys"]),
    k("CPU-Z", "CPUID.CPU-Z", &["cpu-z", "cpuz"]),
    k("HWiNFO", "REALiX.HWiNFO", &["hwinfo"]),
    k("CrystalDiskInfo", "CrystalDewWorld.CrystalDiskInfo", &["crystaldiskinfo", "crystal disk info"]),
    k("CrystalDiskMark", "CrystalDewWorld.CrystalDiskMark", &["crystaldiskmark", "crystal disk mark"]),
    k("Rufus", "Rufus.Rufus", &["rufus"]),
    k("WinBox", "Mikrotik.Winbox", &["winbox"]),
    k("Advanced IP Scanner", "Famatech.AdvancedIPScanner", &["advanced ip scanner"]),
    k("TreeSize Free", "JAMSoftware.TreeSize.Free", &["treesize", "tree size"]),
    k("PDF-XChange Editor", "TrackerSoftware.PDF-XChangeEditor", &["pdf-xchange editor", "pdf exchange editor"]),
    k("Parsec", "Parsec.Parsec", &["parsec"]),
    k("Cursor", "Anysphere.Cursor", &["cursor"]),
    k("iCloud", "Apple.iCloud", &["icloud"]),
    k("iTunes", "Apple.iTunes", &["itunes"]),
    k("Java 8 (JRE)", "Oracle.JavaRuntimeEnvironment", &["java platform se 8", "java 8 update", "java"]),
    k("Microsoft OneDrive", "Microsoft.OneDrive", &["onedrive", "one drive"]),
    k("WeMod", "WeMod.WeMod", &["wemod"]),
    // Bản dùng thử (trialware), tải miễn phí từ RARLab.
    k("WinRAR", "RARLab.WinRAR", &["winrar"]),
    k("Ventoy", "Ventoy.Ventoy", &["ventoy"]),
    k("WinSCP", "WinSCP.WinSCP", &["winscp"]),
    k("VirtualBox", "Oracle.VirtualBox", &["virtualbox"]),
    k("Steam", "Valve.Steam", &["steam"]),
];

struct DrvKnown {
    name: &'static str,
    provider: &'static str,
    id: &'static str,
    keys: &'static [&'static str],
    page: &'static str,
}

/// Gói phần mềm phần cứng trong thư viện. `vendor` = đọc phiên bản từ trang tải chính hãng; `page` = hãng không công bố số phiên bản.
const DRIVER_CATALOG: &[DrvKnown] = &[
    DrvKnown { name: "Corsair iCUE", provider: "winget", id: "Corsair.iCUE.5|Corsair.iCUE.4", keys: &["icue"], page: "https://www.corsair.com/us/en/s/downloads" },
    DrvKnown { name: "NVIDIA app (phần mềm quản lý, không phải driver VGA)", provider: "vendor", id: "nvidiaapp", keys: &["nvidia app"], page: "https://www.nvidia.com/en-us/software/nvidia-app/" },
    DrvKnown { name: "ASRock Polychrome RGB", provider: "vendor", id: "asrock", keys: &["polychrome", "asrock rgb", "asrrgbled"], page: "https://www.asrock.com/support/index.asp" },
    DrvKnown { name: "Flydigi Space Station", provider: "vendor", id: "flydigi", keys: &["flydigi"], page: "https://shops.flydigi.com/pages/game-center" },
    DrvKnown { name: "HECATE (Edifier) chuột", provider: "page", id: "", keys: &["hecate"], page: "https://hecategaming.com/en-global/pages/driver-download-center" },
    DrvKnown { name: "Thermalright TRCC (tản nhiệt AIO)", provider: "vendor", id: "trcc", keys: &["trcc"], page: "https://www.thermalright.com/support/download/" },
    DrvKnown { name: "Máy in tem TG96", provider: "page", id: "", keys: &["tg96"], page: "https://www.bing.com/search?q=TG96+label+printer+driver+download" },
];

/// Kết quả "Kiểm tra tất cả" còn mới trong khoảng này thì bỏ qua (GitHub giới hạn ~60 lượt/giờ).
const FRESH_HOURS: i64 = 6;
/// Đổi khi cách lấy phiên bản thay đổi → kết quả cũ trong cache bị bỏ.
const CACHE_RULE: &str = "v4";

#[derive(Clone, Default)]
pub struct Check {
    pub latest: String,
    pub url: String,
    pub file_name: String,
    pub sha256: String,
    pub source: String,
    pub itype: String,
    pub checked_at: String,
    pub error: String,
    pub busy: bool,
    pub downloading: bool,
    /// Nguồn đã cho kết quả này (kết quả cũ từ nguồn khác bị bỏ qua).
    pub provider: String,
    /// File vừa tải + đã đủ tin cậy để thay vào thư viện chưa (SHA256 khớp hoặc đúng người ký).
    pub verified: Option<(String, bool)>,
}

#[derive(Default)]
pub struct AutoState {
    /// 0 rảnh · 1 đang kiểm tra · 2 đã có kế hoạch, chờ xác nhận · 3 đang cập nhật
    pub phase: u8,
    pub startup: bool,
    pub plan: Vec<Task>,
    pub current: String,
    pub index: usize,
    pub done: Vec<String>,
    pub failed: Vec<String>,
    pub notes: Vec<String>,
}

#[derive(Default)]
pub struct UpState {
    pub devices: Option<Vec<Value>>,
    pub scanning: bool,
    pub wu: Option<Vec<Value>>,
    pub wu_busy: bool,
    pub wu_checked: String,
    pub wu_error: String,
    pub results: HashMap<String, Check>,
    pub cache_loaded: bool,
    pub auto: AutoState,
    /// Tiến độ mới nhất của từng mục đang tải / copy / cài (để giao diện vẽ lại được sau khi chuyển trang).
    pub progress: HashMap<String, UpProgress>,
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub key: String,
    /// "sw" = phần mềm, "drv" = driver
    pub group: &'static str,
    pub hw: bool,
    #[serde(skip)]
    pub hwids: Vec<String>,
    pub update_id: String,
    pub page: String,
    pub lib_id: String,
    pub name: String,
    pub provider: String,
    pub id: String,
    #[serde(skip)]
    pub keys: Vec<String>,
    pub custom: bool,
    pub removable: bool,
    pub in_library: bool,
    pub lib_version: String,
    pub installed: String,
    pub latest: String,
    pub url: String,
    pub file_name: String,
    #[serde(skip)]
    pub sha256: String,
    pub source: String,
    #[serde(skip)]
    pub itype: String,
    pub error: String,
    pub busy: bool,
    pub downloading: bool,
    pub checked_at: String,
    /// Nhãn trạng thái + tông màu (0 trung tính, 1 xanh, 2 đỏ, 3 cam = có bản mới, 4 xanh dương = đang làm)
    pub status: String,
    pub tone: i32,
    pub newer: bool,
    /// Bộ cài trong thư viện cũ hơn bản mới nhất.
    pub lib_update: bool,
    /// Lý do không thay được bộ cài thư viện (rỗng nếu thay được hoặc không cần).
    pub lib_note: String,
    /// Máy đang cài bản cũ hơn (cần cài lên máy).
    pub install_update: bool,
    /// Tiến độ đang chạy (tải / copy vào thư viện / cài), None khi rảnh.
    pub progress: Option<UpProgress>,
}

// ------------------------------------------------------------------ phiên bản

fn version_parts(v: &str) -> Vec<u64> {
    let mut parts = Vec::new();
    let mut current = String::new();
    for ch in v.chars() {
        if ch.is_ascii_digit() { current.push(ch); } else if !current.is_empty() { parts.push(current.parse().unwrap_or(0)); current.clear(); }
    }
    if !current.is_empty() { parts.push(current.parse().unwrap_or(0)); }
    parts
}

/// So sánh số: "131.0.10" > "131.0.9", "24.09" == "24.9", "1.2" == "1.2.0", "7.2.5 (51704)" == "7.2.51704".
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    for (x, y) in [(a, b), (b, a)] {
        if let (Some(open), Some(close)) = (x.rfind('('), x.rfind(')')) {
            if open < close {
                let build = x[open + 1..close].trim();
                if !build.is_empty() && build.chars().all(|c| c.is_ascii_digit())
                    && version_parts(y).last().map(|n| n.to_string()) == Some(build.trim_start_matches('0').to_string()) {
                    return Ordering::Equal;
                }
            }
        }
    }
    let (pa, pb) = (version_parts(a), version_parts(b));
    for i in 0..pa.len().max(pb.len()) {
        match pa.get(i).copied().unwrap_or(0).cmp(&pb.get(i).copied().unwrap_or(0)) {
            Ordering::Equal => continue,
            other => return other,
        }
    }
    Ordering::Equal
}

pub fn valid_winget_id(id: &str) -> bool {
    id.len() >= 3 && id.len() <= 120 && id.contains('.')
        && id.chars().all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c))
        && id.chars().next().map(|c| c.is_ascii_alphanumeric()).unwrap_or(false)
}

fn age_hours(iso: &str) -> Option<i64> {
    let time = chrono::DateTime::parse_from_rfc3339(iso).ok()?;
    Some((chrono::Utc::now() - time.with_timezone(&chrono::Utc)).num_hours())
}

/// "32.0.15.6636" (số Windows ghi) → "566.36" (số NVIDIA công bố).
fn nvidia_version(windows: &str) -> String {
    let parts: Vec<&str> = windows.split('.').collect();
    if parts.len() != 4 { return windows.to_string(); }
    let digits = format!("{}{}", parts[2], parts[3]);
    if digits.len() < 5 || !digits.chars().all(|c| c.is_ascii_digit()) { return windows.to_string(); }
    let tail = &digits[digits.len() - 5..];
    format!("{}.{}", &tail[..3], &tail[3..])
}

fn class_label(class: &str) -> &'static str {
    match class {
        "DISPLAY" => "Card màn hình", "NET" => "Mạng", "MEDIA" => "Âm thanh", "BLUETOOTH" => "Bluetooth",
        "SYSTEM" => "Chipset / hệ thống", "HDC" | "SCSIADAPTER" => "Ổ cứng / lưu trữ", "CAMERA" | "IMAGE" => "Camera",
        "BIOMETRIC" => "Vân tay / khuôn mặt", "USB" => "USB", _ => "Thiết bị",
    }
}

/// Tên tiến trình để biết app còn đang mở sau khi cài.
pub fn process_of(id: &str) -> &'static str {
    match id {
        "Google.Chrome" => "chrome", "Mozilla.Firefox" => "firefox", "Microsoft.Edge" => "msedge",
        "Brave.Brave" => "brave", "Opera.Opera" => "opera", "VideoLAN.VLC" => "vlc", "Zoom.Zoom" => "Zoom",
        "OBSProject.OBSStudio" => "obs64", "Microsoft.VisualStudioCode" => "Code", "Notepad++.Notepad++" => "notepad++",
        "Telegram.TelegramDesktop" => "Telegram", "Discord.Discord" => "Discord", "Valve.Steam" => "steam",
        "Foxit.FoxitReader" => "FoxitPDFReader", "DucFabulous.UltraViewer" => "UltraViewer_Desktop",
        "Daum.PotPlayer" => "PotPlayerMini64", "voidtools.Everything" => "Everything", "ShareX.ShareX" => "ShareX",
        _ => "",
    }
}

fn default_type(provider: &str, itype: &str) -> String {
    if !itype.is_empty() { return itype.to_string(); }
    match provider { "chrome" | "edge" => "msi".into(), "firefox" => "nullsoft".into(), _ => String::new() }
}

// ------------------------------------------------------------------ cache

fn cache_path(base: &Path) -> PathBuf { base.join("Settings").join("update-cache.json") }

fn load_cache(app: &App, up: &mut UpState) {
    if up.cache_loaded { return; }
    up.cache_loaded = true;
    let Ok(body) = std::fs::read_to_string(cache_path(&app.base())) else { return };
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(body.trim_start_matches('\u{feff}')) else { return };
    for (key, v) in map {
        if text(&v, "Rule") != CACHE_RULE { continue; }
        up.results.entry(key).or_insert(Check {
            latest: text(&v, "Version"), url: text(&v, "Url"), file_name: text(&v, "FileName"), sha256: text(&v, "Sha256"),
            source: text(&v, "Source"), itype: text(&v, "Type"), checked_at: text(&v, "checkedAt"), provider: text(&v, "Provider"),
            ..Default::default()
        });
    }
}

fn save_cache(app: &App, up: &UpState) {
    let map: serde_json::Map<String, Value> = up.results.iter()
        .filter(|(_, c)| !c.latest.is_empty() && !c.checked_at.is_empty())
        .filter_map(|(key, c)| {
            let provider = &c.provider;
            if provider.is_empty() || matches!(provider.as_str(), "wu" | "page") { return None; }
            Some((key.clone(), json!({
                "checkedAt": c.checked_at, "Version": c.latest, "Url": c.url, "Rule": CACHE_RULE, "Provider": provider,
                "Type": c.itype, "FileName": c.file_name, "Sha256": c.sha256, "Source": c.source,
            })))
        }).collect();
    let _ = crate::store::atomic_write(&cache_path(&app.base()), &Value::Object(map));
}

// ------------------------------------------------------------------ dựng danh sách

fn chosen_ids(store: &Store) -> Vec<String> {
    store.settings.get("UpdateChosen").and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default()
}

fn custom_sources(store: &Store) -> Vec<(String, String)> {
    store.settings.get("UpdateSources").and_then(Value::as_array).map(|list| {
        list.iter().map(|v| (text(v, "name"), text(v, "id"))).filter(|(_, id)| valid_winget_id(id)).collect()
    }).unwrap_or_default()
}

fn device_entry(d: &Value) -> Entry {
    let name = text(d, "Name");
    let class = text(d, "Class");
    let vendor = format!("{} {}", text(d, "Provider"), text(d, "Manufacturer")).to_lowercase();
    let count = d.get("Count").and_then(Value::as_u64).unwrap_or(1);
    let display = class == "DISPLAY";
    let nvidia = display && vendor.contains("nvidia");
    let page = if display && (vendor.contains("advanced micro") || vendor.contains("amd")) {
        "https://www.amd.com/en/support/download/drivers.html"
    } else if vendor.contains("intel") {
        "https://www.intel.com/content/www/us/en/support/detect.html"
    } else { "" };
    let version = text(d, "Version");
    let date = text(d, "Date");
    Entry {
        group: "drv", hw: true,
        key: if nvidia { format!("hw:nvidia:{name}") } else { format!("hw:{}|{}", text(d, "Inf"), version) },
        name: if count > 1 { format!("{name} (+{} thiết bị)", count - 1) } else { name.clone() },
        provider: if nvidia { "nvidia".into() } else { "wu".into() },
        id: if nvidia { name.clone() } else { text(d, "Inf") },
        installed: if nvidia { nvidia_version(&version) } else { version },
        hwids: d.get("HardwareIds").and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_lowercase)).collect()).unwrap_or_default(),
        source: format!("{} · {} · {}{}", class_label(&class), text(d, "Provider"), text(d, "Inf"),
            if date.is_empty() || date.as_str() < "2000" { String::new() } else { format!(" · ngày {date}") }),
        page: page.into(),
        ..Default::default()
    }
}

fn wu_version(u: &Value) -> String {
    let title = text(u, "Title");
    title.split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .map(|t| t.trim_matches('.'))
        .rfind(|t| t.matches('.').count() >= 1 && t.split('.').all(|p| !p.is_empty())).map(str::to_string)
        .unwrap_or_else(|| text(u, "Date"))
}

fn apply_windows_update(up: &UpState, entries: &mut Vec<Entry>) {
    let updates = up.wu.clone().unwrap_or_default();
    let mut used = vec![false; updates.len()];
    for e in entries.iter_mut().filter(|e| e.hw) {
        let matches: Vec<usize> = (0..updates.len())
            .filter(|&i| { let id = text(&updates[i], "HardwareId").to_lowercase(); !id.is_empty() && e.hwids.contains(&id) })
            .collect();
        for &i in &matches { used[i] = true; }
        if e.provider != "wu" { continue; }
        e.busy = up.wu_busy;
        e.error = if up.wu.is_none() { up.wu_error.clone() } else { String::new() };
        if up.wu.is_none() { continue; }
        e.checked_at = up.wu_checked.clone();
        let best = matches.iter().copied().max_by(|&a, &b| text(&updates[a], "Date").cmp(&text(&updates[b], "Date")));
        match best {
            Some(i) => {
                let u = &updates[i];
                e.latest = wu_version(u);
                e.update_id = text(u, "UpdateId");
                e.source = format!("{} · Windows Update: {}", e.source, text(u, "Title"));
            }
            None => {
                e.latest = e.installed.clone();
                e.source = format!("{} · Windows Update không có bản mới hơn", e.source);
            }
        }
    }
    for (i, u) in updates.iter().enumerate() {
        if used[i] { continue; }
        if text(u, "Manufacturer").to_lowercase().contains("nvidia") && text(u, "Class").eq_ignore_ascii_case("display") { continue; }
        let model = text(u, "Model");
        entries.push(Entry {
            group: "drv", hw: true, provider: "wu".into(), key: format!("wu:{}", text(u, "UpdateId")),
            name: if model.is_empty() { text(u, "Title") } else { model },
            id: text(u, "UpdateId"), latest: wu_version(u), update_id: text(u, "UpdateId"), checked_at: up.wu_checked.clone(), busy: up.wu_busy,
            source: format!("Windows Update · {} · {} · thiết bị đang dùng driver chung của Windows", text(u, "Manufacturer"), text(u, "Class")),
            ..Default::default()
        });
    }
}

fn is_downgrade(e: &Entry) -> bool {
    !matches!(e.provider.as_str(), "wu" | "page") && !e.latest.is_empty() && !e.installed.is_empty()
        && compare_versions(&e.latest, &e.installed) == Ordering::Less
}

fn status(e: &Entry) -> (String, i32, bool) {
    if e.downloading { return ("Đang tải / cài…".into(), 4, false); }
    if e.busy { return ("Đang kiểm tra…".into(), 4, false); }
    if !e.error.is_empty() { return ("Lỗi".into(), 2, false); }
    match e.provider.as_str() {
        "page" => return ("Xem trang hãng".into(), 0, false),
        "wu" if !e.update_id.is_empty() => return ("Có bản mới".into(), 3, true),
        "wu" if !e.checked_at.is_empty() => return ("Đã mới nhất".into(), 1, false),
        "wu" => return ("Chưa kiểm tra".into(), 0, false),
        _ => {}
    }
    if e.latest.is_empty() { return ("Chưa kiểm tra".into(), 0, false); }
    // Máy đã mới nhưng bộ cài thư viện còn cũ: vẫn là "có bản mới" (để cập nhật thư viện).
    if e.lib_update && (e.installed.is_empty() || compare_versions(&e.latest, &e.installed) != Ordering::Greater) {
        return ("Thư viện cũ hơn".into(), 3, true);
    }
    let reference = if !e.installed.is_empty() { &e.installed } else { &e.lib_version };
    if reference.is_empty() { return ("Có link tải".into(), 4, false); }
    match compare_versions(&e.latest, reference) {
        Ordering::Greater => ("Có bản mới".into(), 3, true),
        Ordering::Equal => ("Đã mới nhất".into(), 1, false),
        Ordering::Less => ("Nguồn chưa có bản mới".into(), 0, false),
    }
}

/// Toàn bộ danh sách (cả phần mềm lẫn driver) + gợi ý (tên, id winget) chưa được theo dõi.
pub fn entries(app: &App) -> (Vec<Entry>, Vec<(String, String)>) {
    let store = app.snapshot();
    let mut up = app.updates.lock().unwrap_or_else(|e| e.into_inner());
    load_cache(app, &mut up);

    let mut list: Vec<Entry> = CATALOG.iter().map(|k| Entry {
        group: "sw", key: k.id.to_string(), name: k.name.into(), provider: k.provider.into(), id: k.id.into(),
        keys: k.keys.iter().map(|s| s.to_string()).collect(), ..Default::default()
    }).collect();
    for (name, id) in custom_sources(&store) {
        if list.iter().any(|e| e.id.eq_ignore_ascii_case(&id)) { continue; }
        let label = if name.trim().is_empty() { id.clone() } else { name.trim().to_string() };
        list.push(Entry { group: "sw", key: format!("custom:{id}"), keys: vec![label.to_lowercase()], name: label, provider: "winget".into(), id, custom: true, ..Default::default() });
    }
    for d in DRIVER_CATALOG {
        list.push(Entry {
            group: "drv", key: format!("drv:{}", d.name), name: d.name.into(), provider: d.provider.into(), id: d.id.into(),
            keys: d.keys.iter().map(|s| s.to_string()).collect(), page: d.page.into(),
            source: if d.provider == "page" { "Hãng không công bố số phiên bản · mở trang tải chính hãng".into() } else { String::new() },
            ..Default::default()
        });
    }
    if let Some(devices) = &up.devices { list.extend(devices.iter().map(device_entry)); }

    let library_of = |kind: Kind| -> Vec<(String, String, String)> {
        items_of(&store, kind).iter().map(|item| {
            let mut hay = format!("{} {}", name_of(item), text(item, "ProductName"));
            if let Some(names) = item.get("DetectionNames").and_then(Value::as_array) {
                for n in names { if let Some(s) = n.as_str() { hay.push(' '); hay.push_str(s); } }
            }
            let version = { let v = text(item, "PackageVersion"); if v.is_empty() { text(item, "Version") } else { v } };
            (hay.to_lowercase(), version, text(item, "Id"))
        }).collect()
    };
    let library_sw = library_of(Kind::Software);
    let library_drv = library_of(Kind::Driver);
    let library_sw_names: Vec<(Vec<String>, String, String)> = items_of(&store, Kind::Software).iter().map(|item| {
        let version = { let v = text(item, "PackageVersion"); if v.is_empty() { text(item, "Version") } else { v } };
        (library_names(item), version, text(item, "Id"))
    }).collect();
    let installed: Vec<(String, String)> = app.programs().iter().map(|p| (p.name.to_lowercase(), p.version.clone())).collect();
    for e in list.iter_mut() {
        let keys = e.keys.clone();
        let hit = |hay: &str| !keys.is_empty() && keys.iter().any(|k| hay.contains(k.as_str()));
        let library = if e.group == "drv" { &library_drv } else { &library_sw };
        if let Some((_, version, id)) = library.iter().find(|(hay, _, _)| hit(hay)) {
            e.in_library = true; e.lib_version = version.clone(); e.lib_id = id.clone();
        } else if e.group == "sw" && !e.hw {
            // Tên trong thư viện ngắn hơn từ khóa ("Chrome" so với "Google Chrome"): nhận theo tên đầy đủ.
            if let Some((_, version, id)) = library_sw_names.iter().find(|(names, _, _)| names.iter().any(|n| name_covers(n, &e.name))) {
                e.in_library = true; e.lib_version = version.clone(); e.lib_id = id.clone();
            }
        }
        // Gói driver NVIDIA trong thư viện (không phải NVIDIA app) chính là bộ cài driver card này.
        if e.hw && e.provider == "nvidia" {
            if let Some((_, version, id)) = library_drv.iter().find(|(hay, _, _)| hay.contains("nvidia") && !hay.contains("nvidia app")) {
                e.in_library = true; e.lib_version = version.clone(); e.lib_id = id.clone();
            }
        }
        if !e.hw {
            // Nhiều chương trình cùng khớp (vd. "Microsoft Edge" và "Microsoft Edge WebView2 Runtime"): lấy tên ngắn nhất = đúng app chính.
            if let Some((_, version)) = installed.iter().filter(|(hay, _)| hit(hay)).min_by_key(|(hay, _)| hay.len()) { e.installed = version.clone(); }
        }
        if let Some(c) = up.results.get(&e.key) {
            if c.provider.is_empty() || c.provider == e.provider {
                e.latest = c.latest.clone(); e.url = c.url.clone(); e.file_name = c.file_name.clone(); e.sha256 = c.sha256.clone();
                if !c.source.is_empty() { e.source = c.source.clone(); }
                e.itype = c.itype.clone(); e.checked_at = c.checked_at.clone(); e.error = c.error.clone();
                e.busy = c.busy; e.downloading = c.downloading;
            }
        }
    }
    let chosen = chosen_ids(&store);
    for e in list.iter_mut() {
        if chosen.iter().any(|x| x.eq_ignore_ascii_case(&e.id)) && !e.custom { e.removable = true; }
    }
    let mut suggest: Vec<(String, String)> = list.iter()
        .filter(|e| e.group == "sw" && !e.custom && !e.removable && !e.in_library && e.installed.is_empty())
        .map(|e| (e.name.clone(), e.id.clone())).collect();
    suggest.sort_by_key(|(n, _)| n.to_lowercase());
    list.retain(|e| e.hw || e.group == "drv" || e.custom || e.removable || e.in_library || !e.installed.is_empty());
    apply_windows_update(&up, &mut list);
    for e in list.iter_mut() {
        if let Some(c) = up.results.get(&e.key) { if c.downloading { e.downloading = true; } }
        e.progress = up.progress.get(&e.key).cloned();
        if e.in_library && !e.latest.is_empty() && e.provider != "wu" && e.provider != "page" && !is_downgrade(e) {
            e.lib_update = e.lib_version.is_empty() || compare_versions(&e.latest, &e.lib_version) == Ordering::Greater;
            if e.lib_update { if let Err(reason) = library_target(&store, e) { e.lib_note = reason; } }
        }
        e.install_update = !e.installed.is_empty() && e.provider != "vendor" && !e.latest.is_empty() && compare_versions(&e.latest, &e.installed) == Ordering::Greater;
        let (label, tone, newer) = status(e);
        e.status = label; e.tone = tone; e.newer = newer;
    }
    list.sort_by(|a, b| b.in_library.cmp(&a.in_library)
        .then(b.newer.cmp(&a.newer))
        .then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    (list, suggest)
}

pub fn overview(app: &App, group: &str) -> Value {
    let (list, suggest) = entries(app);
    let rows: Vec<&Entry> = list.iter().filter(|e| e.group == group).collect();
    let up = app.updates.lock().unwrap_or_else(|e| e.into_inner());
    json!({
        "entries": rows,
        "suggest": suggest.iter().map(|(n, i)| json!({ "name": n, "id": i })).collect::<Vec<_>>(),
        "scanning": up.scanning, "devicesLoaded": up.devices.is_some(),
        "wuBusy": up.wu_busy, "wuChecked": up.wu_checked, "wuError": up.wu_error,
        "auto": auto_state_locked(&up),
    })
}

// ------------------------------------------------------------------ kiểm tra

/// Kiểm tra các dòng `keys` (4 luồng song song). Dòng Windows Update kích hoạt một lần tìm chung.
pub fn check(app: &App, keys: Vec<String>) {
    let (list, _) = entries(app);
    let wants_wu = list.iter().any(|e| keys.contains(&e.key) && e.provider == "wu");
    if wants_wu { search_windows_update(app); }
    let store = app.snapshot();
    let prefer_of = |e: &Entry| -> String {
        if e.lib_id.is_empty() { return String::new(); }
        store.find(&e.lib_id).and_then(|item| store.resolve_entry(&item).ok())
            .and_then(|p| p.extension().map(|x| x.to_string_lossy().to_lowercase())).filter(|x| x == "exe" || x == "msi" || x == "zip").unwrap_or_default()
    };
    let jobs: VecDeque<(String, String, String, String)> = {
        let mut up = app.updates.lock().unwrap_or_else(|e| e.into_inner());
        list.iter().filter(|e| keys.contains(&e.key) && !e.busy && !matches!(e.provider.as_str(), "wu" | "page"))
            .map(|e| {
                let c = up.results.entry(e.key.clone()).or_default();
                c.busy = true;
                c.provider = e.provider.clone();
                c.error.clear();
                (e.key.clone(), e.provider.clone(), e.id.clone(), prefer_of(e))
            }).collect()
    };
    if jobs.is_empty() { return; }
    app.emit("updates", json!({}));
    let queue = Arc::new(Mutex::new(jobs));
    let remaining = Arc::new(Mutex::new(queue.lock().unwrap_or_else(|e| e.into_inner()).len()));
    for _ in 0..4 {
        let (queue, app, remaining) = (queue.clone(), app.clone(), remaining.clone());
        std::thread::spawn(move || loop {
            let Some((key, provider, id, prefer)) = queue.lock().unwrap_or_else(|e| e.into_inner()).pop_front() else { break };
            let result = winops::run("update.check", json!({ "provider": provider, "id": id, "prefer": prefer }));
            {
                let mut up = app.updates.lock().unwrap_or_else(|e| e.into_inner());
                let c = up.results.entry(key.clone()).or_default();
                c.busy = false;
                match result {
                    Ok(data) => {
                        c.latest = text(&data, "Version"); c.url = text(&data, "Url"); c.file_name = text(&data, "FileName");
                        c.sha256 = text(&data, "Sha256"); c.source = text(&data, "Source"); c.itype = text(&data, "Type");
                        c.error.clear(); c.checked_at = now_iso();
                    }
                    Err(error) => {
                        let message: String = error.to_string().lines().next().unwrap_or("").chars().take(160).collect();
                        if c.latest.is_empty() { c.error = message; } else {
                            c.error.clear();
                            let base = c.source.split(" · ⚠").next().unwrap_or("").to_string();
                            c.source = format!("{base} · ⚠ dùng kết quả {} ({message})", crate::model::ago(&c.checked_at));
                        }
                    }
                }
            }
            let left = { let mut r = remaining.lock().unwrap_or_else(|e| e.into_inner()); *r -= 1; *r };
            if left == 0 {
                let up = app.updates.lock().unwrap_or_else(|e| e.into_inner());
                save_cache(&app, &up);
            }
            app.emit("updates", json!({ "key": key, "left": left }));
        });
    }
}

/// "Kiểm tra tất cả" cho một nhóm. Driver: đọc driver trên máy trước nếu chưa có.
pub fn check_group(app: &App, group: &str, force: bool) {
    let app = app.clone();
    let group = group.to_string();
    std::thread::spawn(move || {
        probe_library_versions(&app);
        if app.installed.lock().unwrap_or_else(|e| e.into_inner()).is_none() { let _ = app.scan_installed(); }
        if group == "drv" && app.updates.lock().unwrap_or_else(|e| e.into_inner()).devices.is_none() { scan_devices(&app); }
        let (list, _) = entries(&app);
        let keys: Vec<String> = list.iter().filter(|e| e.group == group && e.provider != "page")
            .filter(|e| force || group == "drv" || matches!(e.provider.as_str(), "chrome" | "edge" | "firefox")
                || e.latest.is_empty() || !e.error.is_empty() || age_hours(&e.checked_at).map(|h| h >= FRESH_HOURS).unwrap_or(true))
            .map(|e| e.key.clone()).collect();
        if keys.is_empty() {
            app.toast(format!("Mọi mục đã được kiểm tra trong {FRESH_HOURS} giờ qua."), false);
            return;
        }
        check(&app, keys);
    });
}

/// Đọc driver phần cứng đang chạy (chặn).
pub fn scan_devices(app: &App) {
    { let mut up = app.updates.lock().unwrap_or_else(|e| e.into_inner()); if up.scanning { return; } up.scanning = true; }
    app.emit("updates", json!({}));
    let result = winops::run_list("driver.scan", json!({}));
    {
        let mut up = app.updates.lock().unwrap_or_else(|e| e.into_inner());
        up.scanning = false;
        match result {
            Ok(list) => up.devices = Some(list),
            Err(error) => { up.devices = Some(Vec::new()); app.toast(format!("Không đọc được driver trên máy: {error}"), true); }
        }
    }
    app.emit("updates", json!({}));
}

/// Một lần tìm trên Windows Update cho mọi driver (nền, 1–3 phút).
pub fn search_windows_update(app: &App) {
    {
        let mut up = app.updates.lock().unwrap_or_else(|e| e.into_inner());
        if up.wu_busy { return; }
        up.wu_busy = true;
        up.wu_error.clear();
    }
    app.emit("updates", json!({}));
    let app = app.clone();
    std::thread::spawn(move || {
        let result = winops::run_list("driver.wu.search", json!({}));
        {
            let mut up = app.updates.lock().unwrap_or_else(|e| e.into_inner());
            up.wu_busy = false;
            match result {
                Ok(list) => { up.wu = Some(list); up.wu_checked = now_iso(); }
                Err(error) => up.wu_error = error.to_string().lines().next().unwrap_or("").chars().take(160).collect(),
            }
        }
        app.emit("updates", json!({ "wu": true }));
    });
}

/// Sau khi cài driver: đọc lại driver trên máy và Windows Update.
pub fn reset_drivers(app: &App) {
    { let mut up = app.updates.lock().unwrap_or_else(|e| e.into_inner()); up.devices = None; up.wu = None; }
    let app = app.clone();
    std::thread::spawn(move || { scan_devices(&app); search_windows_update(&app); });
}

fn find(app: &App, key: &str) -> Result<Entry> {
    entries(app).0.into_iter().find(|e| e.key == key).ok_or_else(|| anyhow::anyhow!("Không còn mục này trong danh sách."))
}

fn set_downloading(app: &App, key: &str, on: bool) {
    app.updates.lock().unwrap_or_else(|e| e.into_inner()).results.entry(key.to_string()).or_default().downloading = on;
    app.emit("updates", json!({}));
}

fn publish_progress(app: &App, p: UpProgress) {
    app.updates.lock().unwrap_or_else(|x| x.into_inner()).progress.insert(p.key.clone(), p.clone());
    app.emit("updprogress", p);
}

/// Xóa tiến độ của mục (giao diện nhận stage rỗng thì bỏ thanh).
fn clear_progress(app: &App, key: &str) {
    app.updates.lock().unwrap_or_else(|x| x.into_inner()).progress.remove(key);
    app.emit("updprogress", upprogress::indeterminate(key, ""));
}

/// Chạy một thao tác Windows và phát tiến độ (tải / giải nén / copy) của mục `key`. Không giữ khóa nào trong lúc chạy.
fn run_tracked(app: &App, key: &str, operation: &str, args: Value) -> Result<Value> {
    let tracker = Mutex::new(Tracker::new(key));
    winops::run_with_progress(operation, args, &|v| {
        let Some((stage, bytes, total, ms)) = upprogress::parse(v) else { return };
        let out = tracker.lock().unwrap_or_else(|x| x.into_inner()).update(&stage, bytes, total, ms, std::time::Instant::now());
        if let Some(p) = out { publish_progress(app, p); }
    })
}

fn folder_for(base: &Path, e: &Entry) -> PathBuf {
    let root = base.join("Updates");
    if e.group == "drv" { root.join("Driver").join(paths::segment(&e.name)) } else { root.join(paths::segment(&e.name)) }
}

/// Chữ ký số hợp lệ còn phải do đúng nhà phát hành (chữ ký hợp lệ của bất kỳ ai cũng qua là chưa đủ).
/// Nguồn có SHA256 chính thức thì không cần so tên. Hãng chưa biết tên người ký thì chấp nhận chữ ký hợp lệ
/// (link của các hãng này đã bị khóa đúng tên miền trong windows.ps1).
pub fn signer_trusted(provider: &str, id: &str, signer: &str) -> bool {
    let signer = signer.to_lowercase();
    let has = |s: &str| signer.contains(s);
    match provider {
        "chrome" => has("google"),
        "edge" => has("microsoft"),
        "firefox" => has("mozilla"),
        "nvidia" => has("nvidia"),
        "vendor" => match id { "nvidiaapp" => has("nvidia"), "asrock" => has("asrock"), _ => true },
        "winget" => {
            // Mỗi ID ứng viên dạng Publisher.App: tên người ký phải chứa tên nhà phát hành.
            id.split('|').filter_map(|one| one.split('.').next()).any(|publisher| {
                let compact: String = publisher.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
                compact.len() >= 3 && signer.chars().filter(|c| c.is_alphanumeric()).collect::<String>().contains(&compact)
            })
        }
        _ => false,
    }
}

/// Tải bản mới vào Updates\<App> (chặn). Trả thông tin để giao diện hỏi có cài không.
pub fn download(app: &App, key: &str) -> Result<Value> {
    let e = find(app, key)?;
    if e.url.is_empty() { bail!("Bấm kiểm tra trước để lấy link tải."); }
    if is_downgrade(&e) {
        bail!("{} trên máy ({}) mới hơn bản nguồn có ({}). Không tải để tránh cài đè bản cũ.", e.name, e.installed, e.latest);
    }
    let folder = folder_for(&app.base(), &e);
    set_downloading(app, key, true);
    let result = run_tracked(app, key, "update.download", json!({ "url": e.url, "folder": folder.to_string_lossy(), "fileName": e.file_name, "sha256": e.sha256 }));
    clear_progress(app, key);
    set_downloading(app, key, false);
    let data = result?;
    let path = text(&data, "Path");
    let signed = data.get("Signed").and_then(Value::as_bool) == Some(true);
    let hashed = data.get("HashChecked").and_then(Value::as_bool) == Some(true);
    let vendor_zip = e.provider == "vendor" && path.to_lowercase().ends_with(".zip");
    // Thay thư viện chỉ khi SHA256 khớp hoặc chữ ký đúng nhà phát hành (ZIP của hãng không đủ).
    // ZIP của hãng: chữ ký của bộ cài BÊN TRONG được kiểm tra khi thay (library.replace), nên cho qua bước này.
    let library_ok = hashed || vendor_zip || (signed && signer_trusted(&e.provider, &e.id, &text(&data, "Signer")));
    app.updates.lock().unwrap_or_else(|x| x.into_inner()).results.entry(key.to_string()).or_default().verified = Some((path.clone(), library_ok));
    let (library, library_note) = match library_target(&app.snapshot(), &e) {
        Ok(_) if library_ok => (true, String::new()),
        Ok(_) => (false, "File mới chưa đủ tin cậy (không có SHA256 và người ký không khớp hãng) nên không thay vào thư viện.".to_string()),
        Err(reason) => (false, reason),
    };
    // Hãng chỉ phát hành ZIP: không tự cài im lặng, nhưng nếu máy đang cũ hơn (hoặc chưa cài) thì cho phép
    // giải nén và mở bộ cài bên trong để người dùng bấm tiếp, sau khi xác nhận.
    let manual_zip = vendor_zip && (e.installed.is_empty() || compare_versions(&e.latest, &e.installed) == Ordering::Greater);
    Ok(json!({
        "manualZip": manual_zip,
        "path": path, "name": e.name, "latest": e.latest, "signed": signed, "hashChecked": hashed,
        "signer": text(&data, "Signer"), "reused": data.get("Reused").and_then(Value::as_bool).unwrap_or(false),
        "trusted": library_ok || vendor_zip, "vendorZip": vendor_zip,
        "library": library, "libraryNote": library_note, "installNeeded": e.install_update || manual_zip || (e.installed.is_empty() && !library),
    }))
}

/// Thay bộ cài thư viện bằng file vừa tải ở `download` (chặn). Chỉ nhận đúng file đã được kiểm tra.
pub fn replace_downloaded(app: &App, key: &str, path: &str) -> Result<Value> {
    let e = find(app, key)?;
    let verified = app.updates.lock().unwrap_or_else(|x| x.into_inner()).results.get(key).and_then(|c| c.verified.clone());
    let Some((checked_path, ok)) = verified else { bail!("Hãy tải lại bản mới trước khi thay thư viện."); };
    if checked_path != path { bail!("File không phải bản vừa tải và kiểm tra."); }
    if !ok { bail!("File mới chưa đủ tin cậy (không có SHA256 và người ký không khớp hãng) nên không thay vào thư viện."); }
    if !Path::new(path).is_file() { bail!("Không còn file vừa tải: {path}"); }
    let target = library_target(&app.snapshot(), &e).map_err(|reason| anyhow::anyhow!(if reason.is_empty() { "Thư viện không cần thay.".to_string() } else { reason }))?;
    let hashed = !e.sha256.is_empty();
    let message = replace_in_library(app, key, &target, path, hashed, &e.latest, &e.source);
    clear_progress(app, key);
    let message = message?;
    if let Some(c) = app.updates.lock().unwrap_or_else(|x| x.into_inner()).results.get_mut(key) { c.verified = None; }
    let _ = winops::run("update.cleanup", json!({ "folder": folder_for(&app.base(), &e).to_string_lossy(), "updates": app.base().join("Updates").to_string_lossy(), "keep": "" }));
    app.emit("updates", json!({}));
    Ok(json!({ "message": format!("{} {}: {message}.", e.name, e.latest), "path": target.target.display().to_string() }))
}

/// Cài bản vừa tải (chặn). Trả { message, running, process }.
pub fn install(app: &App, key: &str, path: &str) -> Result<Value> {
    let e = find(app, key)?;
    let process = process_of(&e.id).to_string();
    set_downloading(app, key, true);
    let args = json!({ "path": path, "folder": app.base().join("Updates").to_string_lossy(), "type": default_type(&e.provider, &e.itype), "process": process });
    publish_progress(app, upprogress::indeterminate(key, "install"));
    let result = winops::run("update.install", args);
    clear_progress(app, key);
    set_downloading(app, key, false);
    let data = result?;
    app.scan_installed_async();
    Ok(json!({
        "message": winops::message(&data, "Đã cài xong."),
        "running": data.get("Running").and_then(Value::as_bool).unwrap_or(false),
        "interactive": data.get("Interactive").and_then(Value::as_bool).unwrap_or(false),
        "process": process, "name": e.name,
    }))
}

// ------------------------------------------------------------------ cập nhật tất cả

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub key: String,
    pub name: String,
    pub from: String,
    pub latest: String,
    pub wu: bool,
    pub update_id: String,
    pub install: bool,
    #[serde(skip)]
    pub library: Option<LibTarget>,
    pub replace_library: bool,
    /// Ghi chú hiện trong kế hoạch (vd. vì sao không thay được bộ cài thư viện).
    pub note: String,
    #[serde(skip)]
    pub url: String,
    #[serde(skip)]
    pub file_name: String,
    #[serde(skip)]
    pub sha256: String,
    #[serde(skip)]
    pub itype: String,
    #[serde(skip)]
    pub process: String,
    #[serde(skip)]
    pub folder: PathBuf,
    pub source: String,
    pub group: &'static str,
    #[serde(skip)]
    pub provider: String,
    #[serde(skip)]
    pub vendor_id: String,
}

fn extension(name: &str) -> String {
    Path::new(name).extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Các tên một mục thư viện được gọi: tên hiển thị, ProductName, DetectionNames.
fn library_names(item: &Value) -> Vec<String> {
    let mut names = vec![name_of(item), text(item, "ProductName")];
    if let Some(list) = item.get("DetectionNames").and_then(Value::as_array) {
        names.extend(list.iter().filter_map(|n| n.as_str().map(str::to_string)));
    }
    names.retain(|n| !n.trim().is_empty());
    names
}

fn name_words(name: &str) -> Vec<String> {
    name.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// Hai tên là cùng một sản phẩm: các từ của tên này nằm liền nhau trong tên kia (không phân biệt hoa thường/dấu cách).
/// "Firefox" ⊂ "Mozilla Firefox", nhưng "Foxit PDF Editor" ≠ "Foxit PDF Reader".
pub fn name_covers(a: &str, b: &str) -> bool {
    let (wa, wb) = (name_words(a), name_words(b));
    let (short, long) = if wa.len() <= wb.len() { (wa, wb) } else { (wb, wa) };
    if short.is_empty() || short.iter().map(|w| w.chars().count()).sum::<usize>() < 3 { return false; }
    // So cả dạng viết liền ("7zip" = "7 zip").
    let joined = |v: &[String]| v.concat();
    if joined(&short) == joined(&long) { return true; }
    long.windows(short.len()).any(|w| w == short.as_slice())
}

/// Đích thay bộ cài thư viện.
#[derive(Clone, Debug)]
pub struct LibTarget {
    pub id: String,
    /// File sẽ được ghi (luôn nằm trong kho).
    pub target: PathBuf,
    /// Thư mục kho chứa `target`.
    pub root: PathBuf,
    /// Mục đang trỏ ra file ngoài kho: (đường dẫn tương đối mới, khóa kho). File gốc bên ngoài không bị đụng tới.
    pub relocate: Option<(String, &'static str)>,
}

/// Bộ cài thư viện thay được không: .exe/.msi đơn lẻ, đúng sản phẩm, bản thư viện cũ hơn (hoặc không đọc được
/// phiên bản), cùng loại file. `Err` mang lý do để hiện cho người dùng (rỗng = không liên quan, ví dụ không có trong thư viện).
pub fn library_target(store: &Store, e: &Entry) -> std::result::Result<LibTarget, String> {
    if e.lib_id.is_empty() || e.latest.is_empty() { return Err(String::new()); }
    let item = store.find(&e.lib_id).ok_or_else(String::new)?;
    if e.lib_version.is_empty() {
        if !flag(&item, "VersionProbed") { return Err("Chưa đọc được phiên bản bộ cài thư viện; bấm Kiểm tra để đọc.".into()); }
    } else if compare_versions(&e.latest, &e.lib_version) != Ordering::Greater {
        return Err(String::new());
    }
    // "Foxit PDF Reader" không được thay "Foxit PDF Editor", nhưng "Firefox" = "Mozilla Firefox", "VLC" = "VLC media player".
    // Driver/phần mềm hãng: mục thư viện đã được ghép bằng từ khóa riêng của danh mục driver (polychrome, trcc, icue...)
    // hoặc là gói driver NVIDIA của card đang dùng, nên không cần so tên ("Driver Nvidia PC" ≠ "NVIDIA GeForce RTX 5070").
    // Từ khóa nhiều từ của danh mục (vd. "pdf exchange editor") cũng là tên hợp lệ: đủ cụ thể, không nhầm sản phẩm.
    let names = library_names(&item);
    let covered = names.iter().any(|n| name_covers(n, &e.name))
        || e.keys.iter().any(|k| k.split_whitespace().count() >= 2 && names.iter().any(|n| name_covers(n, k)));
    if e.group != "drv" && !covered {
        return Err(format!("Tên mục thư viện \"{}\" không khớp chặt \"{}\"; không tự thay để tránh nhầm sản phẩm.", name_of(&item), e.name));
    }
    if flag(&item, "IsReferenceOnly") { return Err("Mục thư viện là thư mục tham chiếu, không thay tự động.".into()); }
    let path = store.resolve_entry(&item).map_err(|e| e.to_string())?;
    let ext = path.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
    // ZIP portable (vd. WinBox): thay được bằng ZIP portable mới của cùng nguồn (cùng loại file, đã khớp SHA256).
    let portable = !text(&item, "ZipMode").is_empty() || !text(&item, "PortableFolderName").is_empty() || text(&item, "Kind").to_uppercase().starts_with("PORTABLE");
    if portable && !(ext == "zip" && extension(&e.file_name) == "zip") { return Err("Mục thư viện là bản portable/ZIP, chỉ thay bằng ZIP portable mới.".into()); }
    if !portable && !matches!(ext.as_str(), "exe" | "msi") { return Err("Chỉ thay tự động bộ cài .exe/.msi.".into()); }
    let new_ext = extension(&e.file_name);
    // Hãng phát hành dạng .zip (TRCC, ASRock): bộ cài .exe/.msi bên trong ZIP được lấy ra để thay (windows.ps1 library.replace).
    let zip_inner = new_ext == "zip" && e.provider == "vendor";
    if new_ext != ext && !zip_inner { return Err(format!("Bản mới là .{new_ext}, thư viện đang dùng .{ext}; không thay khác loại file.")); }
    let key: &'static str = match text(&item, "AssetRoot").as_str() { "Drivers" | "PrinterDrivers" => "DriverRoot", "Addins" => "AddinRoot", _ => "SetupRoot" };
    let root = store.root_path(key);
    if paths::within(&root, &path) {
        return Ok(LibTarget { id: e.lib_id.clone(), target: path, root, relocate: None });
    }
    // Mục còn trỏ ra ngoài kho: chép bản mới vào kho (<kho>\<tên mục>\<tên file cũ>) và chuyển mục sang trỏ vào đó.
    let file = path.file_name().map(|n| n.to_string_lossy().to_string()).ok_or_else(|| "Đường dẫn bộ cài không hợp lệ.".to_string())?;
    let relative = PathBuf::from(paths::segment(&name_of(&item))).join(&file);
    Ok(LibTarget { id: e.lib_id.clone(), target: root.join(&relative), root, relocate: Some((relative.display().to_string(), key)) })
}

/// Thay bộ cài thư viện bằng file vừa tải (bản cũ trong kho vào Thùng rác) và ghi phiên bản mới vào manifest.
/// `source` phải nằm trong thư mục Updates và đã qua kiểm tra SHA256 / người ký. File `source` bị chuyển đi.
pub fn replace_in_library(app: &App, key: &str, t: &LibTarget, source: &str, hashed: bool, latest: &str, label: &str) -> Result<String> {
    let updates_root = app.base().join("Updates");
    let r = run_tracked(app, key, "library.replace", json!({ "source": source, "target": t.target.to_string_lossy(), "root": t.root.to_string_lossy(),
        "updates": updates_root.to_string_lossy(), "hashChecked": hashed }))?;
    let size = r.get("Size").and_then(Value::as_u64).unwrap_or(0);
    let mut store = app.store.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(item) = store.find_mut(&t.id) {
        item["PackageVersion"] = json!(latest);
        item["VersionSource"] = json!("update");
        item["VersionProbed"] = json!(true);
        if size > 0 { item["Size"] = json!(size); }
        item["UpdatedAt"] = json!(now_iso());
        item["UpdateSource"] = json!(label);
        if let Some((relative, key)) = &t.relocate {
            item["FileName"] = json!(relative);
            item["FileNameRoot"] = json!(key);
            if let Some(object) = item.as_object_mut() { object.remove("SourcePath"); }
        }
    }
    store.save_manifest()?;
    drop(store);
    app.emit("library", json!({}));
    Ok(if t.relocate.is_some() { format!("đã chép bản mới vào kho ({}) và chuyển mục thư viện sang dùng bản này; file gốc bên ngoài giữ nguyên", t.target.display()) }
       else { "đã thay bộ cài thư viện (bản cũ vào Thùng rác)".into() })
}

/// Mục thư viện .exe/.msi chưa có phiên bản: đọc từ chính file (một lần cho mỗi mục), lưu vào manifest.
pub fn probe_library_versions(app: &App) {
    let store = app.snapshot();
    let todo: Vec<(String, PathBuf)> = store.all_items().iter()
        .filter(|item| text(item, "PackageVersion").is_empty() && text(item, "Version").is_empty() && !flag(item, "VersionProbed"))
        .filter_map(|item| store.resolve_entry(item).ok().filter(|p| crate::catalog::versionable(p) && p.is_file()).map(|p| (text(item, "Id"), p)))
        .collect();
    if todo.is_empty() { return; }
    let versions = crate::catalog::file_versions(&todo.iter().map(|(_, p)| p.clone()).collect::<Vec<_>>());
    if versions.is_empty() { return; } // PowerShell lỗi: thử lại lần sau, không đánh dấu đã đọc
    let mut store = app.store.lock().unwrap_or_else(|e| e.into_inner());
    for (id, path) in &todo {
        let Some(version) = versions.get(&paths::normalize(path)) else { continue };
        if let Some(item) = store.find_mut(id) {
            item["VersionProbed"] = json!(true);
            if !version.is_empty() { item["PackageVersion"] = json!(version); item["VersionSource"] = json!("file"); }
        }
    }
    if let Err(error) = store.save_manifest() { app.toast(format!("Không lưu được phiên bản đọc từ bộ cài: {error}"), true); }
}

/// Kế hoạch cập nhật + ghi chú các mục thư viện có bản mới nhưng không thay được (kèm lý do).
fn plan(app: &App) -> (Vec<Task>, Vec<String>) {
    let store = app.snapshot();
    let base = store.base.clone();
    let mut tasks = Vec::new();
    let mut skipped = Vec::new();
    for e in entries(app).0.iter() {
        if e.provider == "page" || !e.error.is_empty() || e.busy { continue; }
        if e.provider == "wu" {
            if !e.update_id.is_empty() {
                tasks.push(Task { key: e.key.clone(), name: e.name.clone(), from: e.installed.clone(), latest: e.latest.clone(), wu: true,
                    update_id: e.update_id.clone(), install: true, library: None, replace_library: false, note: String::new(), url: String::new(), file_name: String::new(),
                    sha256: String::new(), itype: String::new(), process: String::new(), folder: base.join("Updates"), source: e.source.clone(), group: e.group,
                    provider: e.provider.clone(), vendor_id: e.id.clone() });
            }
            continue;
        }
        if e.latest.is_empty() || e.url.is_empty() || is_downgrade(e) { continue; }
        let install = e.provider != "vendor" && !e.installed.is_empty() && compare_versions(&e.latest, &e.installed) == Ordering::Greater;
        let (library, note) = match library_target(&store, e) {
            Ok(t) => (Some(t), String::new()),
            Err(reason) => (None, reason),
        };
        if !note.is_empty() && !install { skipped.push(format!("{}: {note}", e.name)); }
        if !install && library.is_none() { continue; }
        let note = if let Some(t) = &library { if t.relocate.is_some() { "mục đang trỏ ra ngoài kho: chép bản mới vào kho".to_string() } else { String::new() } }
            else if note.is_empty() { note } else { format!("không thay thư viện: {note}") };
        tasks.push(Task {
            key: e.key.clone(), name: e.name.clone(), from: if install { e.installed.clone() } else { e.lib_version.clone() },
            latest: e.latest.clone(), wu: false, update_id: String::new(), install, replace_library: library.is_some(), library, note,
            url: e.url.clone(), file_name: e.file_name.clone(), sha256: e.sha256.clone(), itype: default_type(&e.provider, &e.itype),
            process: process_of(&e.id).into(), folder: folder_for(&base, e), source: e.source.clone(), group: e.group,
            provider: e.provider.clone(), vendor_id: e.id.clone(),
        });
    }
    tasks.sort_by_key(|t| (t.group == "drv", t.wu));
    (tasks, skipped)
}

fn auto_state_locked(up: &UpState) -> Value {
    let a = &up.auto;
    json!({ "phase": a.phase, "startup": a.startup, "plan": a.plan, "current": a.current, "index": a.index,
            "total": a.plan.len(), "done": a.done, "failed": a.failed, "notes": a.notes })
}

pub fn auto_state(app: &App) -> Value { auto_state_locked(&app.updates.lock().unwrap_or_else(|e| e.into_inner())) }

/// Bước 1: kiểm tra mọi nguồn rồi lập kế hoạch (nền). Giao diện nhận sự kiện "autoupdate" để hỏi xác nhận.
pub fn auto_start(app: &App, startup: bool) {
    {
        let mut up = app.updates.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(up.auto.phase, 1 | 3) { return; }
        up.auto = AutoState { phase: 1, startup, ..Default::default() };
    }
    app.emit("autoupdate", auto_state(app));
    let app = app.clone();
    std::thread::spawn(move || {
        probe_library_versions(&app);
        if app.installed.lock().unwrap_or_else(|e| e.into_inner()).is_none() { let _ = app.scan_installed(); }
        if app.updates.lock().unwrap_or_else(|e| e.into_inner()).devices.is_none() { scan_devices(&app); }
        let (list, _) = entries(&app);
        let keys: Vec<String> = list.iter().filter(|e| e.provider != "page")
            .filter(|e| e.group == "drv" || matches!(e.provider.as_str(), "chrome" | "edge" | "firefox")
                || e.latest.is_empty() || !e.error.is_empty() || age_hours(&e.checked_at).map(|h| h >= FRESH_HOURS).unwrap_or(true))
            .map(|e| e.key.clone()).collect();
        check(&app, keys);
        let started = std::time::Instant::now();
        loop {
            std::thread::sleep(std::time::Duration::from_secs(2));
            let busy = {
                let up = app.updates.lock().unwrap_or_else(|e| e.into_inner());
                up.wu_busy || up.scanning || up.results.values().any(|c| c.busy)
            };
            if !busy || started.elapsed().as_secs() > 15 * 60 { break; }
        }
        let (tasks, skipped) = plan(&app);
        // Mục lỗi bị bỏ qua khi lập kế hoạch: phải báo, không được nói "mọi thứ đã mới nhất".
        let unchecked: Vec<String> = entries(&app).0.iter().filter(|e| e.provider != "page" && !e.error.is_empty()).map(|e| e.name.clone()).collect();
        {
            let mut up = app.updates.lock().unwrap_or_else(|e| e.into_inner());
            if !unchecked.is_empty() {
                let more = unchecked.len().saturating_sub(4);
                up.auto.notes.push(format!("Không kiểm tra được {} mục ({}{})", unchecked.len(), unchecked.iter().take(4).cloned().collect::<Vec<_>>().join(", "), if more > 0 { format!(" và {more} mục khác") } else { String::new() }));
            }
            for note in skipped { up.auto.notes.push(format!("Không thay bộ cài thư viện của {note}")); }
            up.auto.phase = if tasks.is_empty() { 0 } else { 2 };
            up.auto.plan = tasks;
        }
        app.emit("autoupdate", auto_state(&app));
        app.emit("updates", json!({}));
    });
}

pub fn auto_cancel(app: &App) {
    let mut up = app.updates.lock().unwrap_or_else(|e| e.into_inner());
    if up.auto.phase == 2 { up.auto = AutoState::default(); }
}

struct Outcome { message: String, running: bool, reboot: bool }

fn run_task(app: &App, task: &Task, updates_root: &Path) -> Result<Outcome> {
    if task.wu {
        let data = winops::run("driver.wu.install", json!({ "updateId": task.update_id }))?;
        return Ok(Outcome { message: winops::message(&data, "Đã cài driver."), running: false,
            reboot: data.get("RebootRequired").and_then(Value::as_bool).unwrap_or(false) });
    }
    let data = run_tracked(app, &task.key, "update.download", json!({ "url": task.url, "folder": task.folder.to_string_lossy(), "fileName": task.file_name, "sha256": task.sha256 }))?;
    let path = text(&data, "Path");
    let signed = data.get("Signed").and_then(Value::as_bool) == Some(true);
    let hashed = data.get("HashChecked").and_then(Value::as_bool) == Some(true);
    let vendor_zip = task.provider == "vendor" && path.to_lowercase().ends_with(".zip");
    if !hashed && !vendor_zip {
        if !signed { bail!("File tải về không có chữ ký số hợp lệ và không có SHA256 để đối chiếu, bỏ qua để an toàn."); }
        let signer = text(&data, "Signer");
        if !signer_trusted(&task.provider, &task.vendor_id, &signer) {
            bail!("Chữ ký số hợp lệ nhưng người ký \"{signer}\" không khớp nhà phát hành của {}; bỏ qua để an toàn.", task.name);
        }
    }
    let mut parts = Vec::new();
    let (mut running, mut reboot) = (false, false);
    // Cài lên máy trước (bộ cài còn nằm trong Updates), lỗi cài không chặn việc cập nhật thư viện.
    let mut install_error = None;
    if task.install {
        publish_progress(app, upprogress::indeterminate(&task.key, "install"));
        match winops::run("update.install", json!({ "path": path, "folder": updates_root.to_string_lossy(), "type": task.itype, "process": task.process, "auto": true })) {
            Ok(r) => {
                running = r.get("Running").and_then(Value::as_bool) == Some(true);
                reboot = r.get("RebootRequired").and_then(Value::as_bool).unwrap_or(false) || winops::message(&r, "").contains("khởi động lại");
                parts.push(format!("đã cài lên máy{}", if reboot { " (cần khởi động lại Windows)" } else { "" }));
            }
            Err(e) => install_error = Some(e),
        }
    }
    let mut replaced = false;
    if let Some(t) = &task.library {
        parts.push(replace_in_library(app, &task.key, t, &path, hashed, &task.latest, &task.source)?);
        replaced = true;
    }
    let keep = if replaced { String::new() } else { path.clone() };
    if let Ok(r) = winops::run("update.cleanup", json!({ "folder": task.folder.to_string_lossy(), "updates": updates_root.to_string_lossy(), "keep": keep })) {
        let n = r.get("Removed").and_then(Value::as_u64).unwrap_or(0);
        if n > 0 { parts.push(format!("dọn {n} bộ cài cũ")); }
    }
    if let Some(e) = install_error {
        bail!("cài lên máy lỗi: {}{}", e.to_string().lines().next().unwrap_or(""), if replaced { " (thư viện vẫn đã được cập nhật)" } else { "" });
    }
    Ok(Outcome { message: parts.join(", "), running, reboot })
}

/// Bước 2 (sau khi người dùng xác nhận): chạy lần lượt các mục `keys` của kế hoạch.
pub fn auto_run(app: &App, keys: Vec<String>) -> Result<()> {
    let tasks: Vec<Task> = {
        let mut up = app.updates.lock().unwrap_or_else(|e| e.into_inner());
        if up.auto.phase != 2 { bail!("Chưa có kế hoạch cập nhật."); }
        let tasks: Vec<Task> = up.auto.plan.iter().filter(|t| keys.contains(&t.key)).cloned().collect();
        if tasks.is_empty() { bail!("Chưa chọn mục nào."); }
        up.auto.plan = tasks.clone();
        up.auto.phase = 3;
        tasks
    };
    app.emit("autoupdate", auto_state(app));
    let app = app.clone();
    std::thread::spawn(move || {
        // Dù luồng kết thúc thế nào (kể cả panic), không để "Cập nhật tất cả" kẹt ở trạng thái đang chạy.
        struct Finish(App);
        impl Drop for Finish {
            fn drop(&mut self) {
                let mut up = self.0.updates.lock().unwrap_or_else(|e| e.into_inner());
                if up.auto.phase != 0 {
                    up.auto.phase = 0;
                    up.auto.current.clear();
                    for c in up.results.values_mut() { c.downloading = false; }
                    drop(up);
                    self.0.emit("autoupdate", auto_state(&self.0));
                    self.0.emit("updates", json!({}));
                }
            }
        }
        let _finish = Finish(app.clone());
        let base = app.base();
        let updates_root = base.join("Updates");
        for (index, task) in tasks.iter().enumerate() {
            {
                let mut up = app.updates.lock().unwrap_or_else(|e| e.into_inner());
                up.auto.index = index + 1;
                up.auto.current = format!("{} → {}", task.name, task.latest);
                up.results.entry(task.key.clone()).or_default().downloading = true;
            }
            app.emit("autoupdate", auto_state(&app));
            app.emit("updates", json!({}));
            let started = std::time::Instant::now();
            let result = run_task(&app, task, &updates_root);
            clear_progress(&app, &task.key);
            let (ok, message) = match &result {
                Ok(o) => (true, o.message.clone()),
                Err(e) => (false, e.to_string().lines().next().unwrap_or("").to_string()),
            };
            let reboot = result.as_ref().map(|o| o.reboot).unwrap_or(false);
            if let Ok(outcome) = &result {
                let mut up = app.updates.lock().unwrap_or_else(|e| e.into_inner());
                if outcome.running { up.auto.notes.push(format!("{} đang mở, hãy mở lại để dùng bản mới", task.name)); }
                if outcome.reboot { up.auto.notes.push(format!("{}: cần khởi động lại Windows", task.name)); }
            }
            {
                let mut up = app.updates.lock().unwrap_or_else(|e| e.into_inner());
                up.results.entry(task.key.clone()).or_default().downloading = false;
                if ok { up.auto.done.push(format!("{} {}", task.name, task.latest)); } else { up.auto.failed.push(format!("{}: {message}", task.name)); }
            }
            let _ = crate::history::append(&base, json!({
                "id": task.key, "name": format!("Cập nhật {} → {}", task.name, task.latest), "mode": "Tự động cập nhật",
                "ok": ok, "cancelled": false, "message": message, "rebootRequired": reboot, "exitCode": if ok { 0 } else { 1 },
                "durationMs": started.elapsed().as_millis() as u64, "logPath": ""
            }));
        }
        { let mut up = app.updates.lock().unwrap_or_else(|e| e.into_inner()); up.auto.phase = 4; up.auto.current.clear(); }
        app.emit("autoupdate", auto_state(&app));
        let _ = app.scan_installed();
        reset_drivers(&app);
        app.emit("library", json!({}));
        { let mut up = app.updates.lock().unwrap_or_else(|e| e.into_inner()); up.auto.phase = 0; }
    });
    Ok(())
}

// ------------------------------------------------------------------ nguồn tự thêm

pub fn add_source(app: &App, name: &str, id: &str) -> Result<()> {
    let id = id.trim();
    if !valid_winget_id(id) { bail!("ID winget không hợp lệ (ví dụ: Notepad++.Notepad++)."); }
    let mut store = app.store.lock().unwrap_or_else(|e| e.into_inner());
    if CATALOG.iter().any(|k| k.id.eq_ignore_ascii_case(id)) {
        let mut chosen = chosen_ids(&store);
        if !chosen.iter().any(|x| x.eq_ignore_ascii_case(id)) { chosen.push(id.to_string()); }
        store.set_setting("UpdateChosen", json!(chosen));
    } else {
        let mut list = custom_sources(&store);
        if list.iter().any(|(_, x)| x.eq_ignore_ascii_case(id)) { bail!("Đã có nguồn này."); }
        list.push((name.trim().to_string(), id.to_string()));
        store.set_setting("UpdateSources", Value::Array(list.into_iter().map(|(n, i)| json!({ "name": n, "id": i })).collect()));
    }
    store.save_settings()
}

pub fn remove_source(app: &App, id: &str) -> Result<()> {
    let mut store = app.store.lock().unwrap_or_else(|e| e.into_inner());
    let chosen: Vec<String> = chosen_ids(&store).into_iter().filter(|x| !x.eq_ignore_ascii_case(id)).collect();
    store.set_setting("UpdateChosen", json!(chosen));
    let list: Vec<Value> = custom_sources(&store).into_iter().filter(|(_, x)| !x.eq_ignore_ascii_case(id))
        .map(|(n, i)| json!({ "name": n, "id": i })).collect();
    store.set_setting("UpdateSources", Value::Array(list));
    store.save_settings()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions() {
        assert_eq!(compare_versions("131.0.10", "131.0.9"), Ordering::Greater);
        assert_eq!(compare_versions("24.09", "24.9"), Ordering::Equal);
        assert_eq!(compare_versions("1.2", "1.2.0"), Ordering::Equal);
        assert_eq!(compare_versions("7.2.5 (51704)", "7.2.51704"), Ordering::Equal);
        assert_eq!(nvidia_version("32.0.15.6636"), "566.36");
    }
}

#[cfg(test)]
mod signer_tests {
    use super::signer_trusted;
    #[test]
    fn known_vendors_must_match_signer() {
        assert!(signer_trusted("chrome", "Google.Chrome", "Google LLC"));
        assert!(!signer_trusted("chrome", "Google.Chrome", "Evil Corp"));
        assert!(signer_trusted("edge", "Microsoft.Edge", "Microsoft Corporation"));
        assert!(signer_trusted("vendor", "asrock", "ASRock Incorporation"));
        assert!(!signer_trusted("vendor", "nvidiaapp", "Somebody Else"));
    }
    #[test]
    fn winget_publisher_matches_signer_or_falls_back_to_hash() {
        assert!(signer_trusted("winget", "Corsair.iCUE.5|Corsair.iCUE.4", "CORSAIR MEMORY, Inc."));
        assert!(!signer_trusted("winget", "Daum.PotPlayer", "Kakao Corp."));
        assert!(!signer_trusted("unknown", "x", "x"));
    }
}

#[cfg(test)]
mod library_tests {
    use super::*;

    fn store_with(item: Value) -> (Store, PathBuf) {
        let base = std::env::temp_dir().join(format!("sai-lib-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&base).unwrap();
        let mut store = Store::load(&base).unwrap();
        store.list_mut("Apps").push(item);
        (store, base)
    }

    fn entry(lib_version: &str, file: &str) -> Entry {
        Entry { name: "Google Chrome".into(), lib_id: "c".into(), lib_version: lib_version.into(), latest: "131.0.1".into(),
                file_name: file.into(), in_library: true, ..Default::default() }
    }

    #[test]
    fn replaces_inside_store_and_relocates_outside_file() {
        let (store, base) = store_with(json!({ "Id": "c", "DisplayName": "Google Chrome", "FileName": "Chrome\\chrome.msi", "AssetRoot": "Packages" }));
        let t = library_target(&store, &entry("120.0", "chrome_131.msi")).unwrap();
        assert!(t.relocate.is_none() && t.target.ends_with("Chrome\\chrome.msi"));

        let (store2, base2) = store_with(json!({ "Id": "c", "DisplayName": "Google Chrome", "SourcePath": "C:\\Elsewhere\\chrome.msi", "FileName": "C:\\Elsewhere\\chrome.msi" }));
        let t = library_target(&store2, &entry("120.0", "x.msi")).unwrap();
        let (relative, key) = t.relocate.clone().unwrap();
        assert_eq!(key, "SetupRoot");
        assert!(relative.ends_with("chrome.msi") && paths::within(&t.root, &t.target));
        let _ = std::fs::remove_dir_all(base);
        let _ = std::fs::remove_dir_all(base2);
    }

    #[test]
    fn portable_zip_is_replaced_only_by_a_new_zip() {
        let (store, base) = store_with(json!({ "Id": "c", "DisplayName": "WinBox", "FileName": "IT\\WinBox.zip", "AssetRoot": "Packages",
            "Kind": "PORTABLE_ZIP", "ZipMode": "Portable", "PortableFolderName": "WinBox Windows" }));
        let mut e = entry("4.3", "WinBox_Windows.zip");
        e.name = "WinBox".into();
        let t = library_target(&store, &e).unwrap();
        assert!(t.relocate.is_none() && t.target.ends_with("IT\\WinBox.zip"));
        e.file_name = "winbox-setup.exe".into();
        assert!(library_target(&store, &e).unwrap_err().contains("ZIP portable"));
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn specific_multi_word_key_counts_as_same_product() {
        let (store, base) = store_with(json!({ "Id": "c", "DisplayName": "PDF Exchange Editor", "FileName": "PDF\\x.msi", "AssetRoot": "Packages" }));
        let mut e = entry("11.0.1.0", "x.msi");
        e.name = "PDF-XChange Editor".into();
        e.keys = vec!["pdf-xchange editor".into(), "pdf exchange editor".into()];
        assert!(library_target(&store, &e).is_ok());
        e.keys = vec!["pdf".into()];
        assert!(library_target(&store, &e).unwrap_err().contains("không khớp"));
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn explains_why_it_cannot_replace() {
        let (store, base) = store_with(json!({ "Id": "c", "DisplayName": "Google Chrome", "FileName": "Chrome\\chrome.exe" }));
        assert!(library_target(&store, &entry("120.0", "x.msi")).unwrap_err().contains(".msi"));
        assert!(library_target(&store, &entry("", "x.exe")).unwrap_err().contains("phiên bản"));
        assert_eq!(library_target(&store, &entry("131.0.1", "x.exe")).unwrap_err(), "");
        let mut other = entry("120.0", "x.exe");
        other.name = "Google Drive".into();
        assert!(library_target(&store, &other).unwrap_err().contains("không khớp"));
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn unknown_library_version_is_replaceable_once_probed() {
        let (store, base) = store_with(json!({ "Id": "c", "DisplayName": "Google Chrome", "FileName": "Chrome\\chrome.exe", "VersionProbed": true }));
        assert!(library_target(&store, &entry("", "x.exe")).is_ok());
        let _ = std::fs::remove_dir_all(base);
    }
}

#[cfg(test)]
mod name_tests {
    use super::name_covers;
    #[test]
    fn same_product_with_different_wording() {
        assert!(name_covers("Firefox", "Mozilla Firefox"));
        assert!(name_covers("VLC", "VLC media player"));
        assert!(name_covers("Zoom", "Zoom Workplace"));
        assert!(name_covers("Chrome", "Google Chrome"));
        assert!(name_covers("7 Zip", "7-Zip"));
        assert!(!name_covers("Visual Studio Code", "VS Code"));
    }
    #[test]
    fn different_products_are_not_mixed() {
        assert!(!name_covers("Foxit PDF Editor", "Foxit PDF Reader"));
        assert!(!name_covers("Zoom", "Zoomit"));
        assert!(!name_covers("", "Chrome"));
    }
}

#[cfg(test)]
mod driver_library_tests {
    use super::*;
    #[test]
    fn driver_entries_skip_name_check_and_accept_vendor_zip() {
        let base = std::env::temp_dir().join(format!("sai-drv-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&base).unwrap();
        let mut store = Store::load(&base).unwrap();
        store.list_mut("Apps").push(json!({ "Id": "t", "DisplayName": "TRCC AIO FAN", "FileName": "Driver\\TRCC AIO FAN.exe" }));
        let mut e = Entry { group: "drv", name: "Thermalright TRCC (tản nhiệt AIO)".into(), provider: "vendor".into(), lib_id: "t".into(),
                            lib_version: "2.1.6.0".into(), latest: "2.1.8".into(), file_name: "TRCC 2.1.8-Setup.zip".into(), ..Default::default() };
        assert!(library_target(&store, &e).is_ok());
        e.provider = "winget".into(); // zip từ nguồn khác hãng: vẫn không thay khác loại
        assert!(library_target(&store, &e).is_err());
        let _ = std::fs::remove_dir_all(base);
    }
}
