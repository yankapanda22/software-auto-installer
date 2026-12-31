//! Trạng thái dùng chung của app (giữ trong `tauri::State`). Mọi trường đều là Arc → clone rẻ để đưa vào luồng nền.
use crate::catalog::{self, Program};
use crate::installer::Queue;
use crate::model::{items_of, Kind};
use crate::store::Store;
use crate::updates::UpState;
use crate::winops;
use anyhow::Result;
use serde_json::json;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter};

#[derive(Clone, Default)]
pub struct Installed {
    pub programs: Vec<Program>,
    pub scanned_at: String,
}

#[derive(Clone)]
pub struct App {
    pub store: Arc<Mutex<Store>>,
    pub install_script: PathBuf,
    pub runtime: Arc<Mutex<PathBuf>>,
    pub queue: Arc<Mutex<Queue>>,
    pub queue_cancel: Arc<AtomicBool>,
    pub job_cancel: Arc<AtomicBool>,
    pub job_busy: Arc<AtomicBool>,
    pub installed: Arc<Mutex<Option<Installed>>>,
    pub scanning: Arc<AtomicBool>,
    pub updates: Arc<Mutex<UpState>>,
    /// (id mục, thư mục bản ghi, ghi bước mở app sau cài?)
    pub recording: Arc<Mutex<Option<(String, PathBuf, bool)>>>,
    pub handle: Arc<Mutex<Option<AppHandle>>>,
}

impl App {
    pub fn new(store: Store, install_script: PathBuf, runtime: PathBuf) -> Self {
        App {
            store: Arc::new(Mutex::new(store)),
            install_script,
            runtime: Arc::new(Mutex::new(runtime)),
            queue: Default::default(),
            queue_cancel: Default::default(),
            job_cancel: Default::default(),
            job_busy: Default::default(),
            installed: Default::default(),
            scanning: Default::default(),
            updates: Default::default(),
            recording: Default::default(),
            handle: Default::default(),
        }
    }

    pub fn snapshot(&self) -> Store { self.store.lock().unwrap_or_else(|e| e.into_inner()).clone() }
    pub fn base(&self) -> PathBuf { self.store.lock().unwrap_or_else(|e| e.into_inner()).base.clone() }
    pub fn runtime(&self) -> PathBuf { self.runtime.lock().unwrap_or_else(|e| e.into_inner()).clone() }

    /// Gửi sự kiện tới giao diện (bỏ qua khi chạy --selftest, không có cửa sổ).
    pub fn emit<S: serde::Serialize + Clone>(&self, event: &str, payload: S) {
        if let Some(handle) = self.handle.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let _ = handle.emit(event, payload);
        }
    }

    pub fn toast(&self, message: impl Into<String>, error: bool) {
        self.emit("toast", json!({ "message": message.into(), "error": error }));
    }

    pub fn programs(&self) -> Vec<Program> {
        self.installed.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|i| i.programs.clone()).unwrap_or_default()
    }

    /// Đọc danh sách phần mềm đã cài từ Registry (chặn tới khi xong). Ghi Settings\installed-programs.txt để tra cứu.
    pub fn scan_installed(&self) -> Result<Installed> {
        if self.scanning.swap(true, Ordering::SeqCst) {
            // Đang có lần quét khác: chờ nó xong rồi dùng kết quả.
            for _ in 0..600 {
                std::thread::sleep(std::time::Duration::from_millis(200));
                if !self.scanning.load(Ordering::SeqCst) { break; }
            }
            return Ok(self.installed.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default());
        }
        struct Reset<'a>(&'a AtomicBool);
        impl Drop for Reset<'_> { fn drop(&mut self) { self.0.store(false, Ordering::SeqCst); } }
        let result = { let _reset = Reset(&self.scanning); winops::run_list("software.scan", json!({})) };
        let rows = result?;
        let mut programs: Vec<Program> = rows.iter().map(Program::from_value).filter(|p| !p.name.is_empty()).collect();
        let portable = crate::installer::portable_installed(&self.snapshot(), &programs);
        programs.extend(portable);
        programs.sort_by_key(|p| p.name.to_lowercase());
        let installed = Installed { programs, scanned_at: crate::model::now_iso() };
        let base = self.base();
        let listing: String = installed.programs.iter().map(|p| format!("{}\t{}\t{}\r\n", p.name, p.version, p.publisher)).collect();
        let _ = std::fs::create_dir_all(base.join("Settings"));
        let _ = std::fs::write(base.join("Settings").join("installed-programs.txt"), format!("\u{feff}{listing}"));
        *self.installed.lock().unwrap_or_else(|e| e.into_inner()) = Some(installed.clone());
        self.emit("installed", json!({ "count": installed.programs.len(), "at": installed.scanned_at }));
        Ok(installed)
    }

    /// Quét nền (không chặn). Dùng khi mở trang thư viện: không có nút quét thủ công.
    pub fn scan_installed_async(&self) {
        let app = self.clone();
        std::thread::spawn(move || {
            if let Err(error) = app.scan_installed() {
                app.toast(format!("Không đọc được danh sách phần mềm đã cài: {error}"), true);
            }
        });
    }

    /// Id mục thư viện → chương trình đã cài khớp.
    pub fn matches(&self, kind: Kind) -> HashMap<String, Program> {
        let store = self.snapshot();
        let items = items_of(&store, kind);
        catalog::match_installed(&items, &self.programs())
    }

}
