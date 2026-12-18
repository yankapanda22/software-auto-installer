# Software Auto Installer

**English** · [Tiếng Việt](#tiếng-việt)

A Windows deployment toolkit written in **Rust + Tauri 2** (plain HTML/CSS/JS UI, embedded PowerShell scripts, a single EXE). It manages **your own library** of installers and drivers, installs them in a queue (silent where possible), checks official sources for newer versions and replaces the installers in your library, and covers printers, network, Defender, browser profiles and backups.

> **The app ships empty.** No installers, drivers or license keys are included. You build the library yourself.
> The UI is bilingual: use the **VI / EN** button at the bottom-left of the sidebar (it follows your Windows language the first time).

## Quick start

1. Download `SoftwareAutoInstaller-vX.Y.Z.zip` from the [Releases](../../releases) page (SHA256 included) and run the EXE. It asks for Administrator rights (needed to install software and drivers).
2. First run shows **"No library yet"**. Click **Choose library** (or *Settings → Library folder*) and pick an empty folder. The app creates `Data\manifest.json` and `Settings\settings.json` there.
3. Add your own content:
   - **Software** page → *Add file* / *Add folder* (or drag & drop `.exe`, `.msi`, `.msix`, `.zip` portable). Set the install mode (Auto/Manual) and silent arguments if needed.
   - **Driver** page → add driver installers or INF folders; the app also reads the drivers on this PC and checks the manufacturers (NVIDIA, ASRock, Thermalright…).
   - **Add-in** page → plug-ins/extras.
   - **Updates** tab → *Check all*, then *Update all*. Newer installers are downloaded (HTTPS + SHA256/signature check) and replace the old file in your library (the old one goes to the Recycle Bin). Each item shows its own progress bar with speed.
4. Select items → **Install** to run the queue. Use *Storage → Backup* to save the whole library as a ZIP, and copy the library folder (or point `SAI_DATA_ROOT` / `data-root.txt` at a shared drive) to use the same library on other PCs.

### Record / replay installer steps (optional)
Needs the FlaUI runtime folder `runtime\` (`FlaUI.Core.dll`, `FlaUI.UIA3.dll`, `Interop.UIAutomationClient.dll`) next to the EXE. It is not included in this repository.

## Build

```powershell
cd src-tauri
cargo clippy --release --all-targets
$env:__COMPAT_LAYER='RunAsInvoker'; cargo test --release   # the test EXE has an Administrator manifest
cargo build --release                                      # -> target\release\SoftwareAutoInstaller.exe
```

Self-test without a window: `SoftwareAutoInstaller.exe --selftest <folder>` (writes `report.json`, `failed` must be 0). Set `SAI_DATA_ROOT` to a temporary folder when testing.

## CI/CD (GitHub Actions)

- `.github/workflows/ci.yml` – every push/PR: clippy (warnings = errors), tests, release build, self-test, EXE uploaded as an artifact.
- `.github/workflows/release.yml` – push a tag such as `v21.1.0` → builds on `windows-latest` and publishes a GitHub Release with the EXE, a ZIP and a `.sha256` file.

```powershell
git tag v21.1.0; git push origin v21.1.0
```
Other PCs: download the EXE from Releases and verify it with the `.sha256` file. The build is not code-signed, so Windows SmartScreen may warn on first run.

## Translating / adding a language
The source text in the code is Vietnamese. `ui/js/i18n.js` translates the rendered text on the fly with the dictionary `ui/js/i18n-en.js`, which is generated:
`node tools/i18n-extract.mjs` (collect strings) → translate into `tools/en-*.json` → `node tools/i18n-build.mjs`. Strings without a translation stay in Vietnamese.

## Security (summary)
Strict CSP (no inline scripts), license keys encrypted with Windows DPAPI and never written to logs or backups, passwords passed to PowerShell via environment variables, downloads only over HTTPS with SHA256 / Authenticode signer checks. See the Vietnamese section below for details.

License: see [LICENSE.txt](LICENSE.txt) (free for commercial and non-commercial use).

---

<a id="tiếng-việt"></a>
# Tiếng Việt

**Ứng dụng phát hành ở trạng thái trống**: không kèm bộ cài, driver hay khóa license nào. Người dùng tự thêm vào thư viện của mình. Giao diện song ngữ, bấm nút **VI / EN** ở góc dưới thanh bên trái để đổi.

**Bắt đầu nhanh:** tải file ZIP ở trang Releases → chạy EXE (cần quyền Administrator) → lần đầu hiện "Chưa có thư viện", bấm *Chọn thư viện* và chọn một thư mục trống → thêm phần mềm/driver bằng *Thêm file / Thêm thư mục* hoặc kéo-thả → vào tab *Cập nhật* bấm *Kiểm tra tất cả* rồi *Cập nhật tất cả* (mỗi mục có thanh tiến độ riêng) → chọn mục rồi *Cài* để chạy hàng đợi. Muốn dùng thư viện trên máy khác: sao chép thư mục thư viện (hoặc trỏ `SAI_DATA_ROOT` / `data-root.txt` tới ổ chung). CI/CD: push tag `v*` để GitHub Actions tự build và phát hành.

Phần mô tả kỹ thuật chi tiết (tiếng Việt) bên dưới.

Bản viết lại hoàn toàn bằng **Rust + Tauri 2**. Backend Rust lo thư viện, hàng đợi cài đặt, kiểm tra cập nhật và mọi thao tác Windows; giao diện là HTML/CSS/JS thuần trong `ui/` (không cần Node/npm), được nhúng thẳng vào một file EXE.

## Cấu trúc

```
src-tauri/            Backend Rust (cargo build ở đây)
  src/main.rs         Khởi động, đăng ký lệnh, --selftest
  src/commands.rs     Lớp lệnh Tauri (giao diện gọi invoke)
  src/state.rs        Trạng thái chung, đọc phần mềm đã cài
  src/store.rs        Data\manifest.json + Settings\settings.json (ghi an toàn, giữ trường cũ)
  src/catalog.rs      Thêm/xóa/nhóm/bộ cài sẵn, nhận diện phần mềm đã cài, CSV, tìm lại file
  src/installer.rs    Hàng đợi cài (install.ps1, PnPUtil cho driver INF)
  src/workflow.rs     Quy trình cài, ghi thao tác bằng FlaUI
  src/updates.rs      Cập nhật phần mềm/driver, "Cập nhật tất cả"
  src/files.rs        Sắp xếp vào kho (SHA256), kiểm tra, sao lưu/khôi phục ZIP
  src/secret.rs       Mã hóa khóa license bằng Windows DPAPI (khóa không đi theo file backup)
  src/dns.rs, browser.rs, history.rs, winops.rs, paths.rs, selftest.rs
  scripts/*.ps1       Script PowerShell nhúng trong EXE (thao tác Windows, engine cài)
ui/                   Giao diện: index.html, css/app.css, js/{core,table,workflow,updates,shell}.js, js/pages/*.js (CSP chặt: không script/handler nội tuyến)
auto/                 Watcher tự build (AutoBuild.ps1) + kết quả build
preview/              Xem trước giao diện bằng dữ liệu giả (không vào EXE)
dist/                 EXE sau khi build
```

## Build

Watcher `auto\AutoBuild.ps1` tự build mỗi khi `src-tauri/` hoặc `ui/` thay đổi, rồi copy EXE vào `dist\`.
Build tay: `cd src-tauri && cargo build --release`.

EXE tìm thư viện theo thứ tự: biến `SAI_DATA_ROOT` → `data-root.txt` cạnh EXE → thư mục đã chọn trong Cài đặt → thư mục EXE hoặc 4 cấp cha có `Data\manifest.json`.

Tự kiểm tra backend (không mở cửa sổ): tạo file `auto\selftest.request`, kết quả ở `auto\selftest\report.json`.

## Cập nhật bộ cài trong thư viện

- Khi thêm .exe/.msi, app đọc phiên bản từ chính file (`PackageVersion`, `VersionSource: file`). Mục cũ chưa có phiên bản được đọc bổ sung khi bấm Kiểm tra hoặc Cập nhật tất cả.
- Có bản mới hơn thư viện thì cả "Cập nhật tất cả" lẫn nút cập nhật từng mục đều thay bộ cài thư viện (bản cũ vào Thùng rác), kể cả khi máy đã có bản mới nhất ("Cập nhật thư viện").
- Mục còn trỏ ra file ngoài kho: bản mới được chép vào kho (`<SetupRoot>\<tên mục>\`) và mục chuyển sang trỏ vào đó; file gốc bên ngoài không bị đụng tới.
- Tên khớp theo từ ("Firefox" = "Mozilla Firefox", "VLC" = "VLC media player") nhưng "Foxit PDF Editor" ≠ "Foxit PDF Reader". Với winget, bản tải ưu tiên cùng loại file với bộ cài thư viện (exe/msi). Bộ cài online được thay bằng bản đầy đủ và bỏ cờ online.
- Mỗi mục đang cập nhật có thanh tiến độ riêng (bảng Cập nhật, trang Driver, dock "Cập nhật tất cả"): tải hiện % · MB/s · thời gian còn lại, thay bộ cài thư viện hiện % · tốc độ copy, cài lên máy hiện thanh không xác định ("Đang cài…") vì bộ cài im lặng không báo %.
- Không thay khi khác loại file (exe ↔ msi) mà nguồn không có bản cùng loại, tên không khớp, mục portable/ZIP/thư mục; lý do hiện ở cột Trạng thái và trong kế hoạch cập nhật.

## Bảo mật (tóm tắt)

- App yêu cầu quyền Administrator; giao diện chạy với CSP `default-src 'self'` nên không nạp mã ngoài.
- Mật khẩu domain/ổ mạng truyền cho PowerShell bằng biến môi trường, không ghi ra `request.json`.
- Khóa license kiểu "Text" lưu mã hóa DPAPI (`dpapi:...`) và không vào `config.json` hay file backup; nhập lại khi khôi phục sang máy khác.
- Tự cập nhật chỉ chạy bộ cài khi có SHA256 khớp, hoặc chữ ký số hợp lệ **và** đúng nhà phát hành.
- `open_path` không mở trực tiếp file chạy được (exe, msi, bat, ps1...), chỉ cho hiện trong thư mục.
- Chạy test: `set __COMPAT_LAYER=RunAsInvoker` rồi `cargo test` (exe test mang manifest Administrator).
