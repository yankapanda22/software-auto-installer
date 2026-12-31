//! Chạy thật hai script PowerShell nhúng trong thư mục tạm (không cài gì lên máy: "bộ cài" trong ZIP là file giả).
use serde_json::{json, Value};
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Temp {
        let dir = std::env::temp_dir().join(format!("sai-ps-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

fn make_zip(path: &Path, entries: &[(&str, &str)]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, body) in entries {
        zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

fn run_ps(temp: &Path, script: &str, body: &str, parameter: &str, config: &Value, result: &Path) -> Value {
    let script_path = temp.join(script);
    std::fs::write(&script_path, format!("\u{feff}{}", body.trim_start_matches('\u{feff}'))).unwrap();
    let config_path = temp.join(format!("{script}.json"));
    // Như app thật: file cấu hình bị khóa trong lúc PowerShell đọc.
    let (_lock, config_path) = crate::paths::write_locked(&config_path, &serde_json::to_vec(config).unwrap()).unwrap();
    let mut child = crate::paths::powershell_command()
        .args(["-NoProfile", "-NonInteractive", "-STA", "-ExecutionPolicy", "Bypass", "-File"]).arg(&script_path)
        .arg(parameter).arg(&config_path)
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
        .spawn().unwrap();
    let started = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if started.elapsed() > Duration::from_secs(90) { let _ = child.kill(); panic!("{script} treo"); }
        std::thread::sleep(Duration::from_millis(100));
    }
    let text = std::fs::read_to_string(result).expect("script không ghi kết quả");
    serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap()
}

fn windows_op(temp: &Path, operation: &str, args: Value) -> Value {
    let result = temp.join("result.json");
    let request = json!({ "operation": operation, "args": args, "resultPath": result });
    run_ps(temp, "windows.ps1", include_str!("../scripts/windows.ps1"), "-RequestPath", &request, &result)
}

fn install_portable(temp: &Path, entries: &[(&str, &str)], dest: &Path) -> Value {
    let zip = temp.join("app.zip");
    make_zip(&zip, entries);
    let result = temp.join("install-result.json");
    let _ = std::fs::remove_file(&result);
    let config = json!({
        "Mode": "Manual", "LaunchFile": zip, "InstallDirectory": dest, "AppName": "App", "ShortcutName": "",
        "ResultPath": result, "CancelPath": temp.join("cancel"), "LogPath": temp.join("run.log"), "ProgressPath": temp.join("progress.json"),
        "CreateShortcut": false, "LaunchAfterInstall": false, "LaunchPath": "", "StripSingleRoot": false, "PostInstallActions": [],
    });
    run_ps(temp, "install.ps1", include_str!("../scripts/install.ps1"), "-ConfigPath", &config, &result)
}

fn ok(result: &Value) -> bool { result.get("ok").and_then(Value::as_bool) == Some(true) }
fn read(path: PathBuf) -> String { std::fs::read_to_string(path).unwrap_or_default() }

#[test]
fn zip_installer_without_valid_signature_is_never_started() {
    let t = Temp::new();
    let zip = t.0.join("Updates").join("vendor.zip");
    make_zip(&zip, &[("Install.txt", "doc"), ("Uninstall.exe", "xxxxxxxxxxxxxxxx"), ("app.exe", "MZ")]);
    let r = windows_op(&t.0, "update.install", json!({ "path": zip, "folder": t.0.join("Updates"), "type": "", "process": "" }));
    let error = r.get("error").and_then(Value::as_str).unwrap_or_default();
    assert!(!ok(&r) && error.contains("chữ ký") && error.contains("app.exe"), "{r}");
}

#[test]
fn library_replace_takes_the_installer_not_the_uninstaller() {
    let t = Temp::new();
    let zip = t.0.join("Updates").join("vendor.zip");
    make_zip(&zip, &[("Uninstall.exe", "uninstaller-uninstaller"), ("App.exe", "new-app"), ("readme.txt", "r")]);
    let root = t.0.join("lib");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("app.exe"), "old").unwrap();
    let r = windows_op(&t.0, "library.replace", json!({ "source": zip, "target": root.join("app.exe"), "root": root,
        "updates": t.0.join("Updates"), "hashChecked": true }));
    assert!(ok(&r), "{r}");
    assert_eq!(read(root.join("app.exe")), "new-app");
}

#[test]
fn portable_install_refuses_a_folder_it_did_not_create() {
    let t = Temp::new();
    let dest = t.0.join("Tools");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("other.txt"), "keep").unwrap();
    let r = install_portable(&t.0, &[("App.exe", "v1")], &dest);
    assert!(!ok(&r), "{r}");
    assert_eq!(read(dest.join("other.txt")), "keep");
}

#[test]
fn portable_install_upgrades_its_own_folder() {
    let t = Temp::new();
    let dest = t.0.join("App");
    assert!(ok(&install_portable(&t.0, &[("App.exe", "v1"), ("old.dll", "d")], &dest)));
    let r = install_portable(&t.0, &[("App.exe", "v2")], &dest);
    assert!(ok(&r), "{r}");
    assert_eq!(read(dest.join("App.exe")), "v2");
    assert!(!dest.join("old.dll").exists());
    assert_eq!(std::fs::read_dir(&t.0).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("App.")).count(), 0);
}

#[test]
fn portable_install_upgrades_an_unmarked_folder_fully_covered_by_the_zip() {
    let t = Temp::new();
    let dest = t.0.join("App");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("App.exe"), "v1").unwrap();
    let r = install_portable(&t.0, &[("App.exe", "v2")], &dest);
    assert!(ok(&r), "{r}");
    assert_eq!(read(dest.join("App.exe")), "v2");
}

#[test]
fn portable_upgrade_keeps_the_old_copy_intact_when_a_file_is_in_use() {
    let t = Temp::new();
    let dest = t.0.join("App");
    assert!(ok(&install_portable(&t.0, &[("App.exe", "v1"), ("a.dll", "a1")], &dest)));
    let lock = std::fs::OpenOptions::new().read(true).share_mode(0).open(dest.join("App.exe")).unwrap();
    let r = install_portable(&t.0, &[("App.exe", "v2"), ("a.dll", "a2")], &dest);
    drop(lock);
    assert!(!ok(&r), "{r}");
    assert_eq!((read(dest.join("App.exe")), read(dest.join("a.dll"))), ("v1".into(), "a1".into()));
}

/// Nạp các hàm của windows.ps1 (không chạy phần điều phối), thay Get-WebText bằng dữ liệu mẫu rồi chạy `body`.
fn with_windows_functions(temp: &Path, body: &str) -> String {
    let script = temp.join("windows.ps1");
    std::fs::write(&script, format!("\u{feff}{}", include_str!("../scripts/windows.ps1").trim_start_matches('\u{feff}'))).unwrap();
    let harness = format!("$ErrorActionPreference = 'Stop'\n$ast = [System.Management.Automation.Language.Parser]::ParseFile('{}', [ref]$null, [ref]$null)\n\
        foreach ($f in $ast.FindAll({{ param($n) $n -is [System.Management.Automation.Language.FunctionDefinitionAst] }}, $false)) {{ . ([scriptblock]::Create($f.Extent.Text)) }}\n{body}\n", script.display());
    let file = temp.join("harness.ps1");
    std::fs::write(&file, format!("\u{feff}{harness}")).unwrap();
    let out = crate::paths::powershell_command().args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"]).arg(&file).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n")
}

#[test]
fn winget_exe_installer_with_silent_switch_can_be_installed_silently() {
    let t = Temp::new();
    let out = with_windows_functions(&t.0, r#"
function Get-WebText([string]$url) {
  if ($url -like '*api.github.com*') { return '[{"type":"dir","name":"26.07"}]' }
  return @'
PackageIdentifier: 7zip.7zip
Installers:
- Architecture: x64
  InstallerType: exe
  InstallerUrl: https://github.com/ip7z/7zip/releases/download/26.07/7z2607-x64.exe
  InstallerSha256: 8E060D5A418D7F546BFE731676C8ECCF7955F529F17B15A33BF4059200C37E49
  InstallerSwitches:
    Silent: /S
    SilentWithProgress: /S
'@
}
$r = Check-Winget '7zip.7zip' 'exe'
"args=" + (Silent-Args $r.Type 'x.exe')
"unsafe=" + (Silent-Args 'switch:/S & calc.exe' 'x.exe')
"#);
    assert_eq!(out, "args=/S\nunsafe=");
}

#[test]
fn font_folder_is_installed_and_reinstall_is_harmless() {
    let t = Temp::new();
    let source = t.0.join("Font");
    std::fs::create_dir_all(source.join("sub")).unwrap();
    for (name, body) in [("A.ttf", "a"), ("sub/B.otf", "b"), ("note.txt", "n")] { std::fs::write(source.join(name), body).unwrap(); }
    let fonts = t.0.join("Fonts");
    std::fs::create_dir_all(&fonts).unwrap();
    std::fs::write(fonts.join("B.otf"), "khac noi dung").unwrap();
    let key = format!("HKCU:\\Software\\SAI-test-{}", uuid::Uuid::new_v4().simple());
    let args = json!({ "path": source, "fontDir": fonts, "registry": key });
    let first = windows_op(&t.0, "font.install", args.clone());
    let second = windows_op(&t.0, "font.install", args);
    let registered = with_windows_functions(&t.0, &format!("(Get-ItemProperty -LiteralPath '{key}').'A (TrueType)'\nRemove-Item -LiteralPath '{key}' -Recurse"));
    assert!(ok(&first) && ok(&second), "{first} {second}");
    assert_eq!((read(fonts.join("A.ttf")), read(fonts.join("B.otf"))), ("a".into(), "khac noi dung".into()));
    assert!(!fonts.join("note.txt").exists());
    assert_eq!((first["data"]["Installed"].as_u64(), second["data"]["Installed"].as_u64(), first["data"]["Conflicts"].as_u64()), (Some(1), Some(0), Some(1)), "{first}");
    assert_eq!(registered, "A.ttf");
}

#[test]
fn delete_is_permanent_and_stays_inside_the_library() {
    let t = Temp::new();
    let root = t.0.join("lib");
    std::fs::create_dir_all(root.join("App")).unwrap();
    std::fs::write(root.join("App").join("setup.exe"), "x").unwrap();
    std::fs::write(t.0.join("outside.exe"), "x").unwrap();
    let outside = windows_op(&t.0, "library.delete", json!({ "path": t.0.join("outside.exe"), "root": root }));
    let whole_root = windows_op(&t.0, "library.delete", json!({ "path": root, "root": root }));
    assert!(!ok(&outside) && !ok(&whole_root), "{outside} {whole_root}");
    assert!(t.0.join("outside.exe").exists());
    // Thư mục bộ cài có file chỉ-đọc và junction trỏ ra ngoài: xóa hết trong kho, không đụng đích của junction.
    let folder = root.join("Font");
    std::fs::create_dir_all(folder.join("sub")).unwrap();
    std::fs::write(folder.join("sub").join("a.ttf"), "a").unwrap();
    let mut readonly = std::fs::metadata(folder.join("sub").join("a.ttf")).unwrap().permissions();
    readonly.set_readonly(true);
    std::fs::set_permissions(folder.join("sub").join("a.ttf"), readonly).unwrap();
    let precious = t.0.join("precious");
    std::fs::create_dir_all(&precious).unwrap();
    std::fs::write(precious.join("keep.txt"), "keep").unwrap();
    assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(folder.join("link")).arg(&precious).output().unwrap().status.success());
    let r = windows_op(&t.0, "library.delete", json!({ "path": folder, "root": root }));
    assert!(ok(&r) && r["data"]["Message"].as_str().unwrap_or_default().contains("xóa hẳn"), "{r}");
    assert!(!folder.exists());
    assert_eq!(read(precious.join("keep.txt")), "keep");
    let r = windows_op(&t.0, "library.delete", json!({ "path": root.join("App").join("setup.exe"), "root": root }));
    assert!(ok(&r), "{r}");
    assert!(!root.join("App").exists() && root.is_dir());
}
