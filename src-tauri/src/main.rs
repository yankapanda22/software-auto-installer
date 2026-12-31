//! Software Auto Installer 21 — Rust (Tauri 2) + giao diện web trong thư mục ../ui.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod browser;
mod catalog;
mod commands;
mod dns;
mod files;
mod history;
mod installer;
mod model;
mod paths;
#[cfg(test)]
mod script_tests;
mod secret;
mod selftest;
mod state;
mod store;
mod upprogress;
mod updates;
mod winops;
mod workflow;

use state::App;

fn fatal(message: &str) -> ! {
    rfd::MessageDialog::new()
        .set_title("Software Auto Installer")
        .set_description(message)
        .set_level(rfd::MessageLevel::Error)
        .show();
    std::process::exit(1);
}

fn main() {
    let scripts = paths::extract_scripts().unwrap_or_else(|e| fatal(&format!("Không chuẩn bị được script Windows: {e:#}")));
    winops::init(scripts.windows.clone());
    let base = paths::base_dir();
    let store = store::Store::load(&base).unwrap_or_else(|e| fatal(&format!("{e:#}")));
    let runtime = paths::runtime_dir(&base);
    let app = App::new(store, scripts.install.clone(), runtime);

    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--selftest") {
        let dir = args.get(i + 1).map(std::path::PathBuf::from).unwrap_or_else(|| base.join("selftest"));
        std::process::exit(selftest::run(&app, &dir));
    }

    let handle_slot = app.handle.clone();
    tauri::Builder::default()
        .manage(app)
        .setup(move |tauri_app| {
            *handle_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(tauri_app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::boot,
            commands::pick_files,
            commands::pick_folder,
            commands::save_file,
            commands::open_path,
            commands::open_url,
            commands::open_tool,
            commands::winop,
            commands::settings_save,
            commands::set_data_root,
            commands::library_list,
            commands::installed_refresh,
            commands::programs_list,
            commands::library_add,
            commands::library_remove,
            commands::library_set_group,
            commands::library_update_item,
            commands::preset_save,
            commands::preset_remove,
            commands::library_export_csv,
            commands::workflow_get,
            commands::workflow_save,
            commands::workflow_clear,
            commands::workflow_record,
            commands::workflow_record_stop,
            commands::queue_state,
            commands::queue_start,
            commands::queue_cancel,
            commands::queue_clear,
            commands::job_cancel,
            commands::files_verify,
            commands::files_arrange,
            commands::files_backup,
            commands::files_restore,
            commands::files_relink_scan,
            commands::files_relink_apply,
            commands::history_list,
            commands::history_log,
            commands::history_archive,
            commands::dns_run,
            commands::browser_list,
            commands::browser_action,
            commands::updates_list,
            commands::updates_check,
            commands::updates_check_all,
            commands::updates_scan_devices,
            commands::updates_download,
            commands::updates_install,
            commands::updates_wu_install,
            commands::updates_replace_library,
            commands::updates_source_add,
            commands::updates_source_remove,
            commands::updates_auto_start,
            commands::updates_auto_state,
            commands::updates_auto_run,
            commands::updates_auto_cancel,
        ])
        .run(tauri::generate_context!())
        .unwrap_or_else(|e| fatal(&format!("Không mở được cửa sổ (cần Microsoft Edge WebView2): {e}")));
}
