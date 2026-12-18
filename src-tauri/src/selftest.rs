//! `--selftest <thư mục>`: kiểm tra backend không cần giao diện (watcher chạy khi có auto\selftest.request).
//! Ghi report.json để Claude đọc: thư viện, khớp phần mềm đã cài, thao tác Windows chỉ-đọc, danh sách cập nhật.
use crate::model::{items_of, name_of, Kind};
use crate::state::App;
use crate::store::text;
use crate::{catalog, files, updates, winops};
use serde_json::{json, Value};
use std::path::Path;
use std::time::Instant;

fn step<F: FnOnce() -> anyhow::Result<Value>>(report: &mut Vec<Value>, name: &str, f: F) {
    let started = Instant::now();
    let result = f();
    let ms = started.elapsed().as_millis() as u64;
    report.push(match result {
        Ok(data) => json!({ "step": name, "ok": true, "ms": ms, "data": data }),
        Err(error) => json!({ "step": name, "ok": false, "ms": ms, "error": format!("{error:#}") }),
    });
}

pub fn run(app: &App, dir: &Path) -> i32 {
    let _ = std::fs::create_dir_all(dir);
    let mut steps = Vec::new();
    step(&mut steps, "library", || {
        let store = app.snapshot();
        Ok(json!({
            "base": store.base.display().to_string(),
            "software": items_of(&store, Kind::Software).len(), "driver": items_of(&store, Kind::Driver).len(), "addin": items_of(&store, Kind::Addin).len(),
            "groups": catalog::groups(&store, Kind::Software).len(), "runtime": app.runtime().display().to_string(),
        }))
    });
    step(&mut steps, "installed", || {
        let installed = app.scan_installed()?;
        let store = app.snapshot();
        let mut matched = Vec::new();
        for kind in [Kind::Software, Kind::Driver] {
            let items = items_of(&store, kind);
            let map = catalog::match_installed(&items, &installed.programs);
            for item in &items {
                let p = map.get(&text(item, "Id"));
                matched.push(json!({ "kind": kind.code(), "item": name_of(item), "program": p.map(|p| p.name.clone()), "version": p.map(|p| p.version.clone()) }));
            }
        }
        Ok(json!({ "programs": installed.programs.len(), "library": matched }))
    });
    for op in ["system.info", "system.status", "security.status", "printer.list", "network.list", "domain.status"] {
        step(&mut steps, op, || winops::run(op, json!({})));
    }
    step(&mut steps, "verify", || {
        let (checked, rows) = files::verify(&app.snapshot());
        Ok(json!({ "checked": checked, "problems": rows }))
    });
    step(&mut steps, "driver.scan", || { updates::scan_devices(app); Ok(json!({ "devices": app.updates.lock().unwrap_or_else(|e| e.into_inner()).devices.as_ref().map(|d| d.len()) })) });
    step(&mut steps, "updates", || {
        let (list, suggest) = updates::entries(app);
        Ok(json!({ "entries": list, "suggest": suggest.len() }))
    });
    step(&mut steps, "update.check chrome", || winops::run("update.check", json!({ "provider": "chrome", "id": "Google.Chrome" })));
    let failed = steps.iter().filter(|s| s.get("ok").and_then(Value::as_bool) != Some(true)).count();
    let report = json!({ "version": env!("CARGO_PKG_VERSION"), "at": crate::model::now_iso(), "failed": failed, "steps": steps });
    let _ = std::fs::write(dir.join("report.json"), serde_json::to_vec_pretty(&report).unwrap_or_default());
    if failed == 0 { 0 } else { 2 }
}
