param([Parameter(Mandatory = $true)][string]$RequestPath)
# Windows operations for Software Auto Installer 21 (embedded in the Tauri EXE).
# Input : JSON request { operation, args, resultPath }
# Output: JSON { ok, data } or { ok:false, error } written to resultPath.
$ErrorActionPreference = 'Stop'
$request = Get-Content -LiteralPath $RequestPath -Raw -Encoding UTF8 | ConvertFrom-Json
$p = $request.args
# Mật khẩu (nếu có) đến qua biến môi trường, không nằm trong request.json. Chỉ giữ trong biến script và
# không truyền làm tham số cmdlet (Module Logging của Windows ghi giá trị tham số cmdlet vào Event Log).
$script:Pw = [string]$env:SAI_PASSWORD
$env:SAI_PASSWORD = $null

$UninstallRoots = @(
  'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall',
  'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall',
  'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall'
)
$DesktopIconIds = @(
  '{20D04FE0-3AEA-1069-A2D8-08002B30309D}', '{645FF040-5081-101B-9F08-00AA002F954E}',
  '{59031a47-3f72-44a7-89c5-5595fe6b30ee}', '{F02C1A0D-BE21-4350-88B0-7367FC96EF3C}',
  '{5399E694-6CE5-4D6C-8FCE-1D8870FDCBA0}'
)

function Test-Admin {
  $principal = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
  return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}
function Require-Admin {
  if (-not (Test-Admin)) { throw 'Thao tác này cần quyền Administrator. Chạy lại app bằng Run as administrator.' }
}
function Valid-Text([string]$text) {
  if ([string]::IsNullOrWhiteSpace($text) -or $text.Length -gt 260) { throw 'Giá trị trống hoặc quá dài.' }
  return $text
}
function New-Credential([string]$user, [switch]$AllowEmpty) {
  if (-not $AllowEmpty -and [string]::IsNullOrEmpty($script:Pw)) { throw 'Chưa nhập mật khẩu.' }
  # Dựng SecureString bằng lời gọi phương thức (không bị Module Logging ghi lại như tham số cmdlet).
  $secure = New-Object Security.SecureString
  foreach ($ch in $script:Pw.ToCharArray()) { $secure.AppendChar($ch) }
  $secure.MakeReadOnly()
  return New-Object Management.Automation.PSCredential((Valid-Text $user), $secure)
}
function Split-Command([string]$command) {
  $command = $command.Trim()
  if ($command.StartsWith('"')) {
    $end = $command.IndexOf('"', 1)
    if ($end -lt 0) { throw 'Chuỗi gỡ cài đặt không hợp lệ.' }
    return @($command.Substring(1, $end - 1), $command.Substring($end + 1).Trim())
  }
  $match = [regex]::Match($command, '(?i)^(.+?\.(exe|cmd|bat))(\s+(.*))?$')
  if ($match.Success) { return @($match.Groups[1].Value, $match.Groups[4].Value) }
  return @($command, '')
}
# Chờ chính tiến trình bộ cài, rồi chờ thêm (tối đa $treeSeconds giây) các tiến trình con nó vừa tạo
# (NSIS Au_.exe, Inno _iu*.tmp). Không dùng Start-Process -Wait: trên PowerShell 5.1 lệnh đó chờ MỌI tiến trình
# hậu duệ, nên bộ cài mở app/trình duyệt ở cuối sẽ làm thao tác treo tới khi app đó đóng.
function Start-AndWait([string]$file, [string]$arguments, [int]$treeSeconds = 300) {
  $params = @{ FilePath = $file; PassThru = $true }
  if (-not [string]::IsNullOrWhiteSpace($arguments)) { $params.ArgumentList = $arguments }
  $process = Start-Process @params
  $null = $process.Handle # giữ handle để đọc được ExitCode sau khi tiến trình thoát
  $process.WaitForExit()
  $code = $process.ExitCode
  $deadline = (Get-Date).AddSeconds($treeSeconds)
  while ((Get-Date) -lt $deadline) {
    $children = @(Get-CimInstance Win32_Process -Filter "ParentProcessId=$($process.Id)" -ErrorAction SilentlyContinue | Where-Object { $_.CreationDate -ge $process.StartTime })
    if ($children.Count -eq 0) { break }
    Start-Sleep -Milliseconds 500
  }
  return $code
}
function Insider-Policy {
  $wu = Get-ItemProperty 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate' -ErrorAction SilentlyContinue
  $preview = Get-ItemProperty 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\PreviewBuilds' -ErrorAction SilentlyContinue
  $reasons = @()
  if ($null -ne $wu.ManagePreviewBuilds -and [int]$wu.ManagePreviewBuilds -eq 0) { $reasons += 'ManagePreviewBuilds=0' }
  if ($null -ne $preview.AllowBuildPreview -and [int]$preview.AllowBuildPreview -eq 0) { $reasons += 'AllowBuildPreview=0' }
  if ($null -ne $wu.DisableWindowsUpdateAccess -and [int]$wu.DisableWindowsUpdateAccess -eq 1) { $reasons += 'DisableWindowsUpdateAccess=1' }
  [ordered]@{ Blocked = ($reasons.Count -gt 0); Reasons = $reasons }
}
function Printer-Ticket([string]$name, $changes = $null) {
  Add-Type -AssemblyName ReachFramework
  Add-Type -AssemblyName System.Printing
  $server = New-Object System.Printing.LocalPrintServer
  $queue = $server.GetPrintQueue($name)
  try {
    $ticket = $queue.UserPrintTicket
    if (-not $ticket) { $ticket = $queue.DefaultPrintTicket }
    $cap = $queue.GetPrintCapabilities($ticket)
    [ordered]@{
      PaperSize = [string]$ticket.PageMediaSize.PageMediaSizeName; Orientation = [string]$ticket.PageOrientation
      DuplexingMode = [string]$ticket.Duplexing; Color = [string]$ticket.OutputColor
      Papers = @($cap.PageMediaSizeCapability | ForEach-Object { [string]$_.PageMediaSizeName } | Select-Object -Unique)
    }
  } finally { $queue.Dispose(); $server.Dispose() }
}
# Bo cai cua mot so hang cap nhat chuong trinh nhung quen sua DisplayVersion trong Registry
# (vd. TRCC 2.1.8 van ghi 2.1.6): doc phien ban tu chinh file exe chinh trong InstallLocation.
$VersionFromExe = @{ 'TRCCCAP' = 'TRCC.exe' }
function Exe-Version($v) {
  $reg = [string]$v.DisplayVersion
  $exeName = $VersionFromExe[[string]$v.DisplayName]
  if (-not $exeName -or [string]::IsNullOrWhiteSpace([string]$v.InstallLocation)) { return $reg }
  try {
    $exe = Join-Path ([string]$v.InstallLocation) $exeName
    if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) { return $reg }
    $m = [regex]::Match([string](Get-Item -LiteralPath $exe).VersionInfo.ProductVersion, '^\d+(\.\d+){1,3}')
    if (-not $m.Success) { return $reg }
    # Giu so thanh phan nhu Registry/hang cong bo (2.1.8.2 -> 2.1.8) de so dung voi ban moi nhat cua hang.
    $parts = $m.Value.Split('.')
    $regCount = if ($reg) { @($reg.Split('.')).Count } else { 3 }
    $want = [Math]::Max(2, [Math]::Min($parts.Count, $regCount))
    $fileVer = ($parts[0..($want - 1)] -join '.')
    $a = [version]$fileVer; $b = $null
    if ([version]::TryParse(($reg -replace '[^\d.]', ''), [ref]$b) -and $a -le $b) { return $reg }
    return $fileVer
  } catch { return $reg }
}
function Installed-Programs {
  $list = @()
  foreach ($root in $UninstallRoots) {
    $scope = if ($root.StartsWith('HKCU')) { 'User' } elseif ($root -like '*WOW6432Node*') { 'x86' } else { 'x64' }
    foreach ($key in @(Get-ChildItem -LiteralPath $root -ErrorAction SilentlyContinue)) {
      $v = Get-ItemProperty -LiteralPath $key.PSPath -ErrorAction SilentlyContinue
      if (-not $v -or [string]::IsNullOrWhiteSpace($v.DisplayName)) { continue }
      if ($v.SystemComponent -eq 1 -or $v.ParentKeyName -or $v.ReleaseType -in @('Update', 'Hotfix', 'Security Update')) { continue }
      $displayVersion = Exe-Version $v
      $list += [ordered]@{
        DisplayName = [string]$v.DisplayName; DisplayVersion = $displayVersion; Publisher = [string]$v.Publisher
        InstallLocation = [string]$v.InstallLocation
        EstimatedSizeKB = if ($v.EstimatedSize) { [int64]$v.EstimatedSize } else { 0 }
        CanUninstall = -not [string]::IsNullOrWhiteSpace($v.UninstallString)
        HasQuietUninstall = -not [string]::IsNullOrWhiteSpace($v.QuietUninstallString)
        Scope = $scope; KeyPath = ($root + '\' + $key.PSChildName)
      }
    }
  }
  return $list
}

# ---------- update check (official sources only) ----------
$UpdateUA = 'SoftwareAutoInstaller/21 (Windows; +https://github.com/microsoft/winget-pkgs)'
function Use-Web {
  [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
  $global:ProgressPreference = 'SilentlyContinue'
}
# Tien do cho giao dien: ghi {stage, bytes, total} vao file progressPath (Rust doc ~4 lan/giay). Khong ghi gi ngoai so lieu.
$script:ProgLast = [DateTime]::MinValue
$script:ProgClock = [Diagnostics.Stopwatch]::StartNew()
# Bộ cài trong ZIP đã giải nén: ưu tiên tên setup/install, rồi file duy nhất, rồi file lớn nhất; bỏ qua trình gỡ.
function Pick-Installer([string]$dir, [string[]]$extensions) {
  $all = @(Get-ChildItem -LiteralPath $dir -Recurse -File | Where-Object { $extensions -contains $_.Extension.ToLower() -and $_.BaseName -notmatch '(?i)^unins|uninstall' })
  $named = @($all | Where-Object { $_.Name -match '(?i)setup|install' })
  if ($named.Count) { return $named[0] }
  return @($all | Sort-Object Length -Descending)[0]
}

# Xoa han file / thu muc, ke ca file chi-doc. Junction / symlink chi go lien ket, khong xoa noi no tro toi.
function Remove-Tree([string]$path) {
  $item = Get-Item -LiteralPath $path -Force
  if (-not ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    if ($item.PSIsContainer) { foreach ($child in @(Get-ChildItem -LiteralPath $path -Force)) { Remove-Tree $child.FullName } }
    else { $item.Attributes = [IO.FileAttributes]::Normal }
  }
  if ($item.PSIsContainer) { [IO.Directory]::Delete($path, $false) } else { [IO.File]::Delete($path) }
}

function Write-Prog([string]$path, [string]$stage, [long]$bytes, [long]$total, [switch]$Force, [long]$ms = 0) {
  if (-not $path) { return }
  $now = [DateTime]::UtcNow
  if (-not $Force -and ($now - $script:ProgLast).TotalMilliseconds -lt 200) { return }
  $script:ProgLast = $now
  try { [IO.File]::WriteAllText($path, ('{"stage":"' + $stage + '","bytes":' + $bytes + ',"total":' + $total + ',"ms":' + $ms + '}')) } catch {}
}
# Copy theo khoi 1 MB de bao tien do; tra ve so byte da chep.
function Copy-WithProgress([string]$src, [string]$dst, [string]$progressPath, [string]$stage) {
  $in = New-Object IO.FileStream($src, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::Read, 1048576)
  try {
    $out = New-Object IO.FileStream($dst, [IO.FileMode]::Create, [IO.FileAccess]::Write, [IO.FileShare]::None, 1048576)
    try {
      $total = $in.Length; $done = [long]0; $sw = [Diagnostics.Stopwatch]::StartNew()
      $buf = New-Object byte[] 1048576
      Write-Prog $progressPath $stage 0 $total -Force
      while (($n = $in.Read($buf, 0, $buf.Length)) -gt 0) {
        $out.Write($buf, 0, $n); $done += $n
        Write-Prog $progressPath $stage $done $total -ms $sw.ElapsedMilliseconds
      }
      $out.Flush()
      Write-Prog $progressPath $stage $done $total -Force -ms $sw.ElapsedMilliseconds
      return $done
    } finally { $out.Dispose() }
  } finally { $in.Dispose() }
}
# Tai HTTPS theo khoi 256 KB, bao tien do (bytes / tong neu server cho biet).
function Download-WithProgress([string]$url, [string]$part, [string]$progressPath) {
  $req = [Net.HttpWebRequest]::Create($url)
  $req.UserAgent = $UpdateUA
  $req.ReadWriteTimeout = 60000
  $resp = $req.GetResponse()
  try {
    if ($resp.ResponseUri.Scheme -ne 'https') { throw 'Server chuyển hướng sang kết nối không an toàn (không phải HTTPS).' }
    $total = [long]$resp.ContentLength; if ($total -lt 0) { $total = 0 }
    $stream = $resp.GetResponseStream()
    try {
      $out = New-Object IO.FileStream($part, [IO.FileMode]::Create, [IO.FileAccess]::Write, [IO.FileShare]::None, 262144)
      try {
        $buf = New-Object byte[] 262144; $done = [long]0; $sw = [Diagnostics.Stopwatch]::StartNew()
        Write-Prog $progressPath 'download' 0 $total -Force
        while (($n = $stream.Read($buf, 0, $buf.Length)) -gt 0) {
          $out.Write($buf, 0, $n); $done += $n
          Write-Prog $progressPath 'download' $done $total -ms $sw.ElapsedMilliseconds
        }
        $out.Flush()
        if ($total -gt 0 -and $done -ne $total) { throw ('Tải thiếu dữ liệu (' + $done + '/' + $total + ' byte).') }
        Write-Prog $progressPath 'download' $done $(if ($total -gt 0) { $total } else { $done }) -Force -ms $sw.ElapsedMilliseconds
      } finally { $out.Dispose() }
    } finally { $stream.Dispose() }
  } finally { $resp.Close() }
}
function Get-WebText([string]$url, [switch]$Browser) {
  $wc = New-Object Net.WebClient
  # Trang tai cua hang thuong chan User-Agent la -> dung UA trinh duyet
  $wc.Headers['User-Agent'] = $(if ($Browser) { 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0 Safari/537.36' } else { $UpdateUA })
  if ($Browser) { $wc.Headers['Accept'] = 'text/html,application/xhtml+xml'; $wc.Headers['Accept-Language'] = 'en-US,en;q=0.9' }
  $wc.Encoding = [Text.Encoding]::UTF8
  try { return $wc.DownloadString($url) } finally { $wc.Dispose() }
}
function Version-Key([string]$v) {
  (@([regex]::Matches($v, '\d+') | Select-Object -First 6 | ForEach-Object { $_.Value.PadLeft(12, '0') })) -join '.'
}
function File-FromUrl([string]$url, [string]$fallback) {
  try { $name = [Uri]::UnescapeDataString(([Uri]$url).Segments[-1]) } catch { $name = '' }
  if ($name -notmatch '\.(exe|msi|msix|zip|7z)$') { $name = $fallback }
  return ($name -replace '[\\/:*?"<>|]', '_')
}
function Silent-Args([string]$type, [string]$file) {
  switch -Regex ($type) {
    '^msi$' { return '/qn /norestart' }
    '^nullsoft$' { return '/S' }
    '^nvidia$' { return '-s -noreboot' }
    '^inno$' { return '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP-' }
    '^(wix|burn)$' { return '/quiet /norestart' }
    default {
      # 'switch:<tham so>' tu manifest winget: chi nhan cac co don gian dang /S, -q, --silent (khong co gia tri tuy y).
      if ($type -match '^switch:((?:/|--?)[A-Za-z][A-Za-z0-9_=-]*(?: (?:/|--?)[A-Za-z][A-Za-z0-9_=-]*){0,7})$') { return $Matches[1] }
      return $null
    }
  }
}
function Check-Edge {
  # Nguon chinh thuc cua Microsoft (cap nhat ngay khi Edge phat hanh)
  $data = Get-WebText 'https://edgeupdates.microsoft.com/api/products' | ConvertFrom-Json
  $stable = @($data | Where-Object { $_.Product -eq 'Stable' })[0]
  $rel = @($stable.Releases | Where-Object { $_.Platform -eq 'Windows' -and $_.Architecture -eq 'x64' } | Sort-Object { Version-Key $_.ProductVersion } -Descending)[0]
  if (-not $rel) { throw 'Không đọc được phiên bản Edge từ Microsoft.' }
  $art = @($rel.Artifacts | Where-Object { $_.ArtifactName -eq 'msi' })[0]
  if (-not $art -or -not $art.Location) { throw 'Microsoft chưa công bố file MSI cho bản Edge mới nhất.' }
  $v = [string]$rel.ProductVersion
  [ordered]@{ Version = $v; Url = [string]$art.Location; Type = 'msi'; FileName = "MicrosoftEdgeEnterpriseX64_$v.msi"
    Source = 'Microsoft · Edge Enterprise MSI 64-bit'; Sha256 = $(if ($art.HashAlgorithm -eq 'SHA256') { [string]$art.Hash } else { '' }) }
}
function Check-Chrome {
  # Chi lay ban dang phat cho MOI NGUOI (fraction lon nhat), khong lay ban dang phat thu cho mot phan nho nguoi dung.
  # File MSI cua Google luon la ban phat rong rai nay.
  $data = Get-WebText 'https://versionhistory.googleapis.com/v1/chrome/platforms/win64/channels/stable/versions/all/releases?filter=endtime=none' | ConvertFrom-Json
  $serving = @($data.releases | Sort-Object @{ Expression = { [double]$_.fraction }; Descending = $true }, @{ Expression = { Version-Key $_.version }; Descending = $true })
  if ($serving.Count -eq 0) { throw 'Không đọc được phiên bản Chrome đang phát hành.' }
  $v = [string]$serving[0].version
  [ordered]@{ Version = $v; Url = 'https://dl.google.com/dl/chrome/install/googlechromestandaloneenterprise64.msi'
    Type = 'msi'; FileName = "GoogleChromeEnterprise64_$v.msi"; Source = 'Google · bản Enterprise MSI 64-bit (cài im lặng được)'; Sha256 = '' }
}
function Check-Nvidia([string]$gpu) {
  # Nguon chinh thuc NVIDIA: tra ma san pham (pfid/psid) roi hoi dich vu driver cua NVIDIA (Game Ready, WHQL, DCH)
  $name = ($gpu -replace '(?i)^NVIDIA\s+', '').Trim()
  if (-not $name) { throw 'Thiếu tên card NVIDIA.' }
  [xml]$xml = Get-WebText 'https://www.nvidia.com/Download/API/lookupValueSearch.aspx?TypeID=3'
  $items = @($xml.LookupValueSearch.LookupValues.LookupValue)
  $hit = @($items | Where-Object { ([string]$_.Name).Trim() -ieq $name })[0]
  if (-not $hit) { $hit = @($items | Where-Object { ([string]$_.Name).Trim() -ieq ('NVIDIA ' + $name) })[0] }
  if (-not $hit) { throw "Danh sách tra cứu driver của NVIDIA chưa có $name." }
  $psid = [string]$hit.ParentID; $pfid = [string]$hit.Value
  $osid = $(if ([Environment]::OSVersion.Version.Build -ge 22000) { 135 } else { 57 })
  $api = "https://gfwsl.geforce.com/services_toolkit/services/com/nvidia/services/AjaxDriverService.php?func=DriverManualLookup&psid=$psid&pfid=$pfid&osID=$osid&languageCode=1033&beta=0&isWHQL=1&dltype=-1&dch=1&upCRD=0&qnf=0&sort1=0&numberOfResults=1"
  $data = Get-WebText $api | ConvertFrom-Json
  $info = @($data.IDS)[0].downloadInfo
  if (-not $info -or -not $info.Version) { throw 'NVIDIA không trả về phiên bản driver cho card này.' }
  $v = [string]$info.Version
  $url = ([string]$info.DownloadURL) -replace '^http://', 'https://'
  # Đúng tên miền nvidia.com hoặc tên miền con (không nhận "evilnvidia.com").
  if ($url -notmatch '^https://([a-z0-9-]+\.)*nvidia\.com/') { throw 'Link tải NVIDIA không hợp lệ.' }
  [ordered]@{ Version = $v; Url = $url; Type = 'nvidia'; FileName = (File-FromUrl $url "NVIDIA_$v.exe")
    Source = ('NVIDIA · ' + [uri]::UnescapeDataString([string]$info.Name) + ' · ' + $name); Sha256 = '' }
}
function Max-Version($pairs) {
  # $pairs: danh sach @{ V = '1.2.3'; ... } -> phan tu co phien ban lon nhat
  @($pairs | Sort-Object { Version-Key $_.V } -Descending)[0]
}
function Check-Vendor([string]$id) {
  # Doc so phien ban + link tai tu trang tai CHINH THUC cua hang (link chi chap nhan dung ten mien cua hang).
  # Khong dung 'return' ben trong switch.
  $out = $null
  switch ($id) {
    'nvidiaapp' {
      $html = Get-WebText -Browser 'https://www.nvidia.com/en-us/software/nvidia-app/'
      $hits = @([regex]::Matches($html, 'https://us\.download\.nvidia\.com/nvapp/client/(\d+(?:\.\d+){2,3})/x64/NVIDIA_app_v[\d.]+_x64\.exe') | ForEach-Object { @{ V = $_.Groups[1].Value; U = $_.Value } })
      if ($hits.Count -eq 0) { throw 'Trang NVIDIA app không có link tải bản Windows x64.' }
      $b = Max-Version $hits
      $out = [ordered]@{ Version = $b.V; Url = $b.U; Type = ''; FileName = (File-FromUrl $b.U "NVIDIA_app_v$($b.V)_x64.exe"); Source = 'NVIDIA · trang tải NVIDIA app (x64)'; Sha256 = '' }
    }
    'trcc' {
      $html = Get-WebText -Browser 'https://www.thermalright.com/support/download/'
      $hits = @([regex]::Matches($html, 'https://download\.thermalright\.com/software/TRCC(?:%20|\s)(\d+(?:\.\d+){1,3})-Setup\.zip') | ForEach-Object { @{ V = $_.Groups[1].Value; U = ($_.Value -replace '\s', '%20') } })
      if ($hits.Count -eq 0) { throw 'Trang Thermalright không có link tải TRCC.' }
      $b = Max-Version $hits
      $out = [ordered]@{ Version = $b.V; Url = $b.U; Type = ''; FileName = "TRCC $($b.V)-Setup.zip"; Source = 'Thermalright · trang tải phần mềm điều khiển'; Sha256 = '' }
    }
    'flydigi' {
      $html = Get-WebText -Browser 'https://shops.flydigi.com/pages/game-center'
      $hits = @([regex]::Matches($html, 'https://[a-z0-9.-]+\.(?:flydigi\.com|myqcloud\.com)/PC/SpaceStation4\.0/Flydigi(?:%20|\s)Space(?:%20|\s)Station_setup_(\d+(?:\.\d+){2,3})\.exe') | ForEach-Object { @{ V = $_.Groups[1].Value; U = ($_.Value -replace '\s', '%20') } })
      if ($hits.Count -eq 0) { throw 'Trang Flydigi không có link tải Space Station 4.' }
      $b = Max-Version $hits
      $out = [ordered]@{ Version = $b.V; Url = $b.U; Type = ''; FileName = (File-FromUrl $b.U "Flydigi Space Station_setup_$($b.V).exe"); Source = 'Flydigi · trang tải Space Station'; Sha256 = '' }
    }
    'asrock' {
      # Trang tai rieng cua dung mainboard ASRock trong may (co ca SHA256 cua file)
      $board = Get-CimInstance Win32_BaseBoard | Select-Object -First 1
      if ([string]$board.Manufacturer -notmatch '(?i)asrock') { throw ('Mainboard không phải ASRock (' + [string]$board.Manufacturer + ').') }
      $model = ([string]$board.Product).Trim()
      if (-not $model) { throw 'Không đọc được tên mainboard.' }
      $cpu = [string](Get-CimInstance Win32_Processor | Select-Object -First 1).Manufacturer
      $plats = $(if ($cpu -match '(?i)amd') { @('AMD', 'Intel') } else { @('Intel', 'AMD') })
      $html = $null; $page = ''
      foreach ($pl in $plats) {
        if ($null -eq $html) {
          $try = 'https://www.asrock.com/mb/' + $pl + '/' + [uri]::EscapeDataString($model) + '/Download.html'
          try { $html = Get-WebText $try -Browser; $page = $try } catch { $html = $null }
        }
      }
      if ($null -eq $html) { throw "Không tìm thấy trang tải của mainboard $model trên asrock.com." }
      $hits = @(($html -split '<tr') | Where-Object { $_ -match 'Polychrome RGB ver:' } | ForEach-Object {
        $v = [regex]::Match($_, 'Polychrome RGB ver:\s*(\d+(?:\.\d+){1,3})').Groups[1].Value
        $h = [regex]::Match($_, 'SHA256:\s*([0-9a-fA-F]{64})').Groups[1].Value
        $u = [regex]::Match($_, 'https://download\.asrock\.com/[^"''\s]+\.zip').Value
        if ($v -and $u) { @{ V = $v; U = $u; H = $h } }
      })
      if ($hits.Count -eq 0) { throw "Trang tải mainboard $model không có ASRock Polychrome RGB." }
      $b = Max-Version $hits
      $out = [ordered]@{ Version = $b.V; Url = $b.U; Type = ''; FileName = (File-FromUrl $b.U "PolychromeRGB(v$($b.V)).zip"); Source = "ASRock · trang tải mainboard $model"; Sha256 = $b.H }
    }
    default { throw 'Hãng chưa hỗ trợ đọc phiên bản.' }
  }
  $out
}
function Wu-Session {
  $session = New-Object -ComObject Microsoft.Update.Session
  $session.ClientApplicationID = 'Software Auto Installer'
  $searcher = $session.CreateUpdateSearcher()
  $searcher.ServerSelection = 2   # luon hoi may chu Windows Update cua Microsoft
  return @($session, $searcher)
}
function Check-Firefox {
  $data = Get-WebText 'https://product-details.mozilla.org/1.0/firefox_versions.json' | ConvertFrom-Json
  $v = [string]$data.LATEST_FIREFOX_VERSION
  [ordered]@{ Version = $v; Url = "https://download-installer.cdn.mozilla.net/pub/firefox/releases/$v/win64/vi/Firefox%20Setup%20$v.exe"
    Type = 'nullsoft'; FileName = "Firefox Setup $v (vi).exe"; Source = 'Mozilla · 64-bit tiếng Việt (cài im lặng: /S)'; Sha256 = '' }
}
function Check-Winget([string]$id, [string]$prefer = '') {
  if ($id -notmatch '^[A-Za-z0-9][A-Za-z0-9.+_-]{1,120}$' -or $id -notmatch '\.') { throw 'winget ID không hợp lệ (dạng Publisher.App).' }
  $path = 'manifests/' + $id.Substring(0, 1).ToLower() + '/' + ($id.Split('.') -join '/')
  try {
    $list = Get-WebText ('https://api.github.com/repos/microsoft/winget-pkgs/contents/' + $path) | ConvertFrom-Json
  } catch {
    $m = $_.Exception.Message
    if ($m -match '403|429|rate') { throw 'GitHub tạm giới hạn lượt truy vấn (60 lượt/giờ). Thử lại sau ít phút.' }
    if ($m -match '404') { throw "Không tìm thấy $id trong kho winget." }
    throw "Không kết nối được kho winget: $m"
  }
  $versions = @($list | Where-Object { $_.type -eq 'dir' -and $_.name -match '^\d' } | ForEach-Object { [string]$_.name })
  # Bo ban thu (beta/rc/preview...): chu so trong ten khien chung bi tinh la 'moi hon' ban chinh thuc
  $stable = @($versions | Where-Object { $_ -notmatch '(?i)alpha|beta|preview|nightly|canary|insider|[-.]rc|[-.]dev|[-.]pre' })
  if ($stable.Count -gt 0) { $versions = $stable }
  if ($versions.Count -eq 0) { throw "Kho winget chưa có phiên bản nào cho $id." }
  $latest = @($versions | Sort-Object { Version-Key $_ } -Descending)[0]
  $yaml = Get-WebText ('https://raw.githubusercontent.com/microsoft/winget-pkgs/master/' + $path + '/' + $latest + '/' + $id + '.installer.yaml')
  # Doc danh sach Installers theo tung muc (gia tri goc ap dung cho moi muc neu muc khong ghi de)
  $root = @{ Type = ''; Locale = ''; Scope = ''; Silent = '' }
  $cands = New-Object System.Collections.ArrayList
  $cur = $null; $inInstallers = $false; $itemIndent = -1
  foreach ($line in ($yaml -split "`r?`n")) {
    if ($line.Trim() -eq '' -or $line -match '^\s*#') { continue }
    $indent = $line.Length - $line.TrimStart().Length
    if ($indent -eq 0 -and $line -notmatch '^-') {
      $inInstallers = ($line -match '^Installers:')
      if ($line -match '^InstallerType:\s*(\S+)') { $root.Type = $Matches[1] }
      elseif ($line -match '^InstallerLocale:\s*(\S+)') { $root.Locale = $Matches[1] }
      elseif ($line -match '^Scope:\s*(\S+)') { $root.Scope = $Matches[1] }
      continue
    }
    # Bo cai loai 'exe' chi cai im lang duoc bang tham so ghi trong manifest (InstallerSwitches > Silent)
    if (-not $inInstallers) {
      if ($line -match '^\s+Silent:\s*(.+?)\s*$') { $root.Silent = $Matches[1].Trim("'", '"') }
      continue
    }
    if ($line -match '^(\s*)-\s' -and ($itemIndent -lt 0 -or $Matches[1].Length -le $itemIndent)) {
      $itemIndent = $Matches[1].Length
      $cur = [pscustomobject]@{ Arch = ''; Scope = $root.Scope; Type = $root.Type; Locale = $root.Locale; Url = ''; Sha = ''; Silent = $root.Silent }
      [void]$cands.Add($cur)
    }
    if ($null -eq $cur) { continue }
    $kv = $line.TrimStart().TrimStart('-').Trim()
    if ($kv -match '^Architecture:\s*(\S+)') { $cur.Arch = $Matches[1] }
    elseif ($kv -match '^Scope:\s*(\S+)') { $cur.Scope = $Matches[1] }
    elseif ($kv -match '^InstallerType:\s*(\S+)') { $cur.Type = $Matches[1] }
    elseif ($kv -match '^InstallerLocale:\s*(\S+)') { $cur.Locale = $Matches[1] }
    elseif ($kv -match '^InstallerUrl:\s*(\S+)') { $cur.Url = $Matches[1].Trim("'", '"') }
    elseif ($kv -match '^InstallerSha256:\s*([0-9A-Fa-f]{64})') { $cur.Sha = $Matches[1] }
    elseif ($kv -match '^Silent:\s*(.+?)\s*$') { $cur.Silent = $Matches[1].Trim("'", '"') }
  }
  $cands = @($cands | Where-Object { $_.Url -match '^https://' })
  if ($cands.Count -eq 0) { throw "Không đọc được link tải của $id $latest." }
  # Uu tien: bo cai thuong (khong MSIX) > khong phai zip/portable > ngon ngu en/vi/trung lap > x64 > cai cho may
  $best = $cands | Sort-Object {
    $score = 0
    # Thư viện đang dùng .exe thì ưu tiên bản .exe (và ngược lại) để thay được bộ cài cũ
    $candExt = switch -Regex ([string]$_.Type) { 'msi|wix' { 'msi' } 'zip' { 'zip' } default { 'exe' } }
    if ($prefer -and $candExt -eq $prefer) { $score += 64 }
    if ($_.Type -notin @('msix', 'appx', 'msstore')) { $score += 32 }
    if ($_.Type -notin @('zip', 'portable') -and $_.Url -notmatch '(?i)portable|\.zip$') { $score += 16 }
    if ($_.Locale -eq '' -or $_.Locale -match '^(en|vi)') { $score += 8 }
    if ($_.Arch -eq 'x64') { $score += 4 } elseif ($_.Arch -in @('x86', 'neutral', '')) { $score += 2 }
    if ($_.Scope -ne 'user') { $score += 1 }
    $score
  } -Descending | Select-Object -First 1
  $ext = switch -Regex ($best.Type) { 'msi|wix' { '.msi' } 'zip' { '.zip' } default { '.exe' } }
  $type = [string]$best.Type
  if ($type -eq 'exe' -and $best.Silent) { $type = 'switch:' + $best.Silent }
  [ordered]@{ Version = $latest; Url = $best.Url; FileName = (File-FromUrl $best.Url ($id + '_' + $latest + $ext))
    Type = $type; Source = ('winget · ' + $id + $(if ($best.Arch) { ' · ' + $best.Arch } else { '' })); Sha256 = $best.Sha }
}

try {
  $result = switch ($request.operation) {
    'system.info' {
      $os = Get-CimInstance Win32_OperatingSystem
      $cs = Get-CimInstance Win32_ComputerSystem
      $cpu = Get-CimInstance Win32_Processor | Select-Object -First 1
      $bios = Get-CimInstance Win32_BIOS -ErrorAction SilentlyContinue
      $version = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
      $disks = @(Get-CimInstance Win32_LogicalDisk -Filter 'DriveType=3' | ForEach-Object { [ordered]@{ Drive = $_.DeviceID; Label = [string]$_.VolumeName; Size = [int64]$_.Size; Free = [int64]$_.FreeSpace } })
      $ips = @(Get-CimInstance Win32_NetworkAdapterConfiguration -Filter 'IPEnabled=True' -ErrorAction SilentlyContinue | ForEach-Object { @($_.IPAddress) } | Where-Object { $_ -match '^\d+\.\d+\.\d+\.\d+$' })
      [ordered]@{
        ComputerName = $env:COMPUTERNAME; UserName = $env:USERNAME; IsAdmin = (Test-Admin)
        OS = [string]$os.Caption; DisplayVersion = [string]$version.DisplayVersion
        Build = ([string]$version.CurrentBuildNumber + '.' + [string]$version.UBR); Architecture = [string]$os.OSArchitecture
        Manufacturer = [string]$cs.Manufacturer; Model = [string]$cs.Model; Serial = [string]$bios.SerialNumber
        Cpu = ([string]$cpu.Name).Trim(); Cores = [int]$cpu.NumberOfCores; Threads = [int]$cpu.NumberOfLogicalProcessors
        RamTotal = [int64]$cs.TotalPhysicalMemory; RamFree = ([int64]$os.FreePhysicalMemory * 1024)
        BootTime = $os.LastBootUpTime.ToUniversalTime().ToString('o')
        Domain = [string]$cs.Domain; PartOfDomain = [bool]$cs.PartOfDomain
        Disks = $disks; IPv4 = $ips
      }
    }
    'system.status' {
      $power = Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Power' -ErrorAction SilentlyContinue
      $computer = Get-CimInstance Win32_ComputerSystem
      $insider = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\WindowsSelfHost\Applicability' -ErrorAction SilentlyContinue
      $selection = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\WindowsSelfHost\UI\Selection' -ErrorAction SilentlyContinue
      $branch = [string]$(if ($selection.UIBranch) { $selection.UIBranch } else { $insider.BranchName })
      $content = [string]$(if ($selection.UIContentType) { $selection.UIContentType } else { $insider.ContentType })
      $ring = [string]$(if ($selection.UIRing) { $selection.UIRing } else { $insider.Ring })
      $version = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
      [ordered]@{
        ComputerName = $env:COMPUTERNAME; IsAdmin = (Test-Admin)
        Hibernation = ([int]$power.HibernateEnabled -eq 1); Hiberfile = Test-Path ($env:SystemDrive + '\hiberfil.sys')
        AutomaticPagefile = [bool]$computer.AutomaticManagedPagefile
        Pagefiles = @(Get-CimInstance Win32_PageFileSetting | ForEach-Object { [ordered]@{ Name = $_.Name; InitialSize = $_.InitialSize; MaximumSize = $_.MaximumSize } })
        Domain = $computer.Domain; Joined = [bool]$computer.PartOfDomain
        InsiderRegistered = ((-not [string]::IsNullOrWhiteSpace($branch)) -or (-not [string]::IsNullOrWhiteSpace($content)) -or (-not [string]::IsNullOrWhiteSpace($ring)))
        InsiderBranch = $branch; InsiderContent = $content; InsiderRing = $ring; InsiderPolicy = (Insider-Policy)
        WindowsProductName = [string]$version.ProductName; WindowsEditionID = [string]$version.EditionID
        WindowsBuild = [string]$version.CurrentBuildNumber; WindowsDisplayVersion = [string]$version.DisplayVersion
      }
    }
    'software.scan' { Installed-Programs }
    'software.uninstall' {
      $keyPath = Valid-Text ([string]$p.keyPath)
      $allowed = $false
      foreach ($root in $UninstallRoots) {
        if ($keyPath.StartsWith($root + '\', [StringComparison]::OrdinalIgnoreCase)) {
          $rest = $keyPath.Substring($root.Length + 1)
          if ($rest -and $rest -notmatch '[\\/]' -and $rest -ne '..') { $allowed = $true }
        }
      }
      if (-not $allowed) { throw 'Khóa Uninstall không hợp lệ.' }
      $v = Get-ItemProperty -LiteralPath $keyPath
      $quiet = [bool]$p.quiet
      $command = if ($quiet -and $v.QuietUninstallString) { [string]$v.QuietUninstallString } else { [string]$v.UninstallString }
      if ([string]::IsNullOrWhiteSpace($command)) { throw 'Ứng dụng không khai báo lệnh gỡ cài đặt.' }
      $guid = [regex]::Match($command, '(?i)msiexec(\.exe)?\s.*?(\{[0-9A-F-]{36}\})')
      if ($guid.Success) {
        $arguments = '/x ' + $guid.Groups[2].Value
        if ($quiet) { $arguments += ' /qn /norestart' }
        $code = Start-AndWait (Join-Path $env:SystemRoot 'System32\msiexec.exe') $arguments
      } else {
        $parts = Split-Command $command
        $code = Start-AndWait $parts[0] $parts[1]
      }
      if ($code -eq 1605) { [ordered]@{ ExitCode = $code; RebootRequired = $false; Message = ([string]$v.DisplayName + ' đã được gỡ trước đó.') } }
      elseif ($code -notin @(0, 3010, 1641)) {
        $hint = switch ($code) { 1602 { ' (người dùng đã hủy)' } 1603 { ' (lỗi chung: thường do app đang chạy)' } 1618 { ' (đang có bộ cài khác chạy, đợi xong rồi thử lại)' } default { '' } }
        throw "Trình gỡ cài đặt trả mã $code$hint."
      }
      else { [ordered]@{ ExitCode = $code; RebootRequired = ($code -in @(3010, 1641)); Message = ('Đã gỡ ' + [string]$v.DisplayName + $(if ($code -ne 0) { ' · cần khởi động lại' } else { '' })) } }
    }
    'printer.list' {
      $default = Get-CimInstance Win32_Printer -Filter 'Default=True' -ErrorAction SilentlyContinue | Select-Object -First 1
      @(Get-Printer | ForEach-Object { [ordered]@{ Name = $_.Name; DriverName = $_.DriverName; PortName = $_.PortName; Shared = [bool]$_.Shared; Default = [bool]($default -and $default.Name -eq $_.Name) } })
    }
    'printer.drivers' { @(Get-PrinterDriver | ForEach-Object { [ordered]@{ Name = $_.Name; Manufacturer = $_.Manufacturer } }) }
    'printer.config' { Printer-Ticket (Valid-Text $p.name) }
    'printer.add' {
      Require-Admin
      $ip = Valid-Text $p.ip; $parsed = $null
      if (-not [Net.IPAddress]::TryParse($ip, [ref]$parsed)) { throw 'IP máy in không hợp lệ.' }
      $port = 'IP_' + $ip
      if (-not (Get-PrinterPort -Name $port -ErrorAction SilentlyContinue)) { Add-PrinterPort -Name $port -PrinterHostAddress $ip }
      Add-Printer -Name (Valid-Text $p.name) -DriverName (Valid-Text $p.driver) -PortName $port
      'Đã thêm máy in.'
    }
    'printer.remove' { Remove-Printer -Name (Valid-Text $p.name); 'Đã xóa máy in.' }
    'printer.default' {
      $printer = Get-CimInstance Win32_Printer | Where-Object { $_.Name -eq (Valid-Text $p.name) } | Select-Object -First 1
      if (-not $printer) { throw 'Không tìm thấy máy in.' }
      $r = Invoke-CimMethod -InputObject $printer -MethodName SetDefaultPrinter
      if ($r.ReturnValue -ne 0) { throw ('Windows từ chối đặt mặc định (mã ' + $r.ReturnValue + ').') }
      'Đã đặt máy in mặc định.'
    }
    'printer.testpage' {
      $printer = Get-CimInstance Win32_Printer | Where-Object { $_.Name -eq (Valid-Text $p.name) } | Select-Object -First 1
      if (-not $printer) { throw 'Không tìm thấy máy in.' }
      $r = Invoke-CimMethod -InputObject $printer -MethodName PrintTestPage
      if ($r.ReturnValue -ne 0) { throw ('Không in được trang thử (mã ' + $r.ReturnValue + ').') }
      'Đã gửi trang in thử.'
    }
    'driver.install' {
      Require-Admin
      $target = Get-Item -LiteralPath (Valid-Text $p.path)
      if ($target.PSIsContainer) {
        if (-not (Get-ChildItem -LiteralPath $target.FullName -Filter *.inf -Recurse -ErrorAction SilentlyContinue | Select-Object -First 1)) { throw 'Thư mục không chứa file INF.' }
        $output = & pnputil.exe /add-driver (Join-Path $target.FullName '*.inf') /subdirs /install 2>&1 | Out-String
      } elseif ($target.Extension -ieq '.inf') {
        $output = & pnputil.exe /add-driver $target.FullName /install 2>&1 | Out-String
      } else { throw 'Driver cần file INF hoặc thư mục chứa INF.' }
      $code = $LASTEXITCODE
      if ($code -eq 259) { [ordered]@{ ExitCode = $code; Message = 'Không có thiết bị phù hợp hoặc driver đã là bản mới nhất. Driver vẫn được thêm vào kho.' } }
      elseif ($code -in @(0, 3010)) { [ordered]@{ ExitCode = $code; RebootRequired = ($code -eq 3010); Message = $(if ($code -eq 3010) { 'Đã cài driver · cần khởi động lại.' } else { 'Đã cài driver.' }) } }
      else { throw ("PnPUtil trả mã $code. " + $output.Trim()) }
    }
    'network.list' { @(Get-CimInstance Win32_LogicalDisk -Filter 'DriveType=4' | ForEach-Object { [ordered]@{ DeviceID = $_.DeviceID; ProviderName = $_.ProviderName; VolumeName = [string]$_.VolumeName } }) }
    'network.map' {
      if ($p.letter -notmatch '^[D-Z]$') { throw 'Chọn ổ D–Z.' }
      $share = ([string]$p.share).Trim().TrimEnd('\')
      if ($share -notmatch '^\\\\[^\\]+\\[^\\]+') { throw 'Đường dẫn phải có dạng \\server\share.' }
      if (Test-Path ($p.letter + ':\')) { throw ('Ổ ' + $p.letter + ': đang được sử dụng.') }
      $params = @{ Name = $p.letter; PSProvider = 'FileSystem'; Root = $share; Persist = $true; Scope = 'Global' }
      if ($p.user) { $params.Credential = New-Credential $p.user -AllowEmpty }
      New-PSDrive @params | Out-Null
      # Ổ được tạo trong phiên Administrator: Explorer của phiên thường có thể chưa thấy cho tới khi đăng nhập lại.
      'Đã kết nối ổ mạng. Nếu Explorer chưa thấy ổ, đăng xuất rồi đăng nhập lại Windows.'
    }
    'network.disconnect' {
      if ($p.letter -notmatch '^[D-Z]$') { throw 'Ổ không hợp lệ.' }
      & net.exe use ($p.letter + ':') /delete /y | Out-Null
      if ($LASTEXITCODE -ne 0) { throw "net use trả mã $LASTEXITCODE" }
      'Đã ngắt ổ mạng.'
    }
    'security.status' {
      $s = Get-MpComputerStatus
      $exclusions = $null
      try { $exclusions = @((Get-MpPreference).ExclusionPath | Where-Object { $_ -and $_ -notlike 'N/A*' }) } catch {}
      [ordered]@{
        AntivirusEnabled = [bool]$s.AntivirusEnabled; RealTimeProtectionEnabled = [bool]$s.RealTimeProtectionEnabled
        IsTamperProtected = [bool]$s.IsTamperProtected; SignatureVersion = [string]$s.AntivirusSignatureVersion
        SignatureUpdated = if ($s.AntivirusSignatureLastUpdated) { $s.AntivirusSignatureLastUpdated.ToUniversalTime().ToString('o') } else { $null }
        QuickScanEnd = if ($s.QuickScanEndTime) { $s.QuickScanEndTime.ToUniversalTime().ToString('o') } else { $null }
        Exclusions = $exclusions; ExclusionsReadable = ($null -ne $exclusions)
      }
    }
    'security.toggle' {
      Require-Admin
      Set-MpPreference -DisableRealtimeMonitoring (-not [bool]$p.enabled)
      $s = Get-MpComputerStatus
      if ([bool]$s.RealTimeProtectionEnabled -ne [bool]$p.enabled) { throw 'Windows chưa áp dụng trạng thái yêu cầu. Kiểm tra Tamper Protection / chính sách tổ chức.' }
      'Đã cập nhật bảo vệ thời gian thực.'
    }
    'security.exclude' {
      Require-Admin
      $resolved = @()
      foreach ($value in @($p.paths)) {
        $target = Get-Item -LiteralPath (Valid-Text ([string]$value))
        if (-not $target.PSIsContainer) { throw ('Mỗi mục loại trừ phải là thư mục: ' + $target.FullName) }
        $resolved += $target.FullName
      }
      if (-not $resolved.Count) { throw 'Chưa chọn thư mục loại trừ.' }
      Add-MpPreference -ExclusionPath @($resolved | Select-Object -Unique)
      ('Đã thêm ' + $resolved.Count + ' thư mục loại trừ.')
    }
    'security.unexclude' { Require-Admin; Remove-MpPreference -ExclusionPath (Valid-Text ([string]$p.path)); 'Đã bỏ loại trừ.' }
    'security.update' { Update-MpSignature; 'Đã cập nhật định nghĩa virus.' }
    'security.quickscan' { Start-MpScan -ScanType QuickScan; 'Quét nhanh hoàn tất. Xem kết quả trong Windows Security.' }
    'system.hibernate' {
      Require-Admin
      $out = & powercfg.exe /hibernate $(if ($p.enabled) { 'on' } else { 'off' }) 2>&1 | Out-String
      if ($LASTEXITCODE -ne 0) { throw ("powercfg trả mã $LASTEXITCODE. " + $out.Trim()) }
      $power = Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Power'
      if (([int]$power.HibernateEnabled -eq 1) -ne [bool]$p.enabled) { throw 'powercfg kết thúc nhưng trạng thái chưa khớp. Kiểm tra chính sách Windows.' }
      $(if ($p.enabled) { 'Đã bật Hibernation.' } else { 'Đã tắt Hibernation.' })
    }
    'system.pagefile' {
      Require-Admin
      $computer = Get-CimInstance Win32_ComputerSystem
      if ($p.mode -eq 'auto') { Set-CimInstance $computer -Property @{ AutomaticManagedPagefile = $true } | Out-Null }
      elseif ($p.mode -eq 'custom') {
        $min = [int]$p.initial; $max = [int]$p.maximum
        if ($min -lt 16 -or $max -lt $min -or $max -gt 1048576) { throw 'Dung lượng: 16–1048576 MB, tối đa không nhỏ hơn ban đầu.' }
        Set-CimInstance $computer -Property @{ AutomaticManagedPagefile = $false } | Out-Null
        $name = $env:SystemDrive + '\pagefile.sys'
        $existing = Get-CimInstance Win32_PageFileSetting | Where-Object Name -eq $name
        if ($existing) { Set-CimInstance $existing -Property @{ InitialSize = [uint32]$min; MaximumSize = [uint32]$max } | Out-Null }
        else { New-CimInstance -ClassName Win32_PageFileSetting -Property @{ Name = $name; InitialSize = [uint32]$min; MaximumSize = [uint32]$max } | Out-Null }
      } elseif ($p.mode -eq 'off') {
        Set-CimInstance $computer -Property @{ AutomaticManagedPagefile = $false } | Out-Null
        Get-CimInstance Win32_PageFileSetting | Remove-CimInstance
      } else { throw 'Chế độ pagefile không hợp lệ.' }
      'Đã lưu. Cần khởi động lại Windows để có hiệu lực.'
    }
    'system.icons' {
      foreach ($branch in @('NewStartPanel', 'ClassicStartMenu')) {
        $key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\HideDesktopIcons\' + $branch
        # Không dùng New-Item -Force trên khóa đã có: Registry provider sẽ XÓA rồi tạo lại khóa, mất các icon ẩn khác (OneDrive…).
        if (-not (Test-Path -LiteralPath $key)) { New-Item -Path $key -Force | Out-Null }
        foreach ($id in $DesktopIconIds) { New-ItemProperty $key -Name $id -Value $(if (@($p.selected) -contains $id) { 0 } else { 1 }) -PropertyType DWord -Force | Out-Null }
      }
      'Đã lưu icon Desktop. Bấm F5 ở Desktop để làm mới.'
    }
    'system.icons.read' {
      $v = Get-ItemProperty -LiteralPath 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\HideDesktopIcons\NewStartPanel' -ErrorAction SilentlyContinue
      @{ Selected = @($DesktopIconIds | Where-Object { ($v -and $null -ne $v.PSObject.Properties[$_] -and [int]$v.$_ -eq 0) -or ((-not $v -or $null -eq $v.PSObject.Properties[$_]) -and $_ -eq '{645FF040-5081-101B-9F08-00AA002F954E}') }) }
    }
    'system.watermark' {
      $hidden = [bool]$p.hidden
      New-ItemProperty -LiteralPath 'HKCU:\Control Panel\Desktop' -Name PaintDesktopVersion -PropertyType DWord -Value $(if ($hidden) { 0 } else { 1 }) -Force | Out-Null
      $(if ($hidden) { 'Đã ẩn chữ build.' } else { 'Đã bật lại chữ build.' })
    }
    'system.activation.history' {
      $windowsId = '55c92734-d682-4d71-983e-d6ec3f16059f'
      $warnings = @(); $licenses = @()
      try {
        $licenses = @(Get-CimInstance SoftwareLicensingProduct -Filter "ApplicationID='$windowsId' AND LicenseStatus=1 AND PartialProductKey IS NOT NULL" -Property PartialProductKey, ProductKeyChannel -ErrorAction Stop |
          Where-Object { $_.PartialProductKey -match '^[A-Z0-9]{5}$' } | ForEach-Object { [ordered]@{ PartialProductKey = $_.PartialProductKey; ProductKeyChannel = $_.ProductKeyChannel } })
      } catch { $warnings += 'Không đọc được giấy phép hiện tại từ Windows (WMI).' }
      $history = @{}
      try {
        Get-WinEvent -FilterHashtable @{ LogName = 'Application'; ProviderName = 'Microsoft-Windows-Security-SPP'; Id = 8230 } -ErrorAction Stop | ForEach-Object {
          $at = $_.TimeCreated.ToUniversalTime().ToString('o')
          foreach ($property in $_.Properties) {
            foreach ($record in ([string]$property.Value -split '(?i)(?=\bAppId=)')) {
              if ($record -notmatch "^AppId=$windowsId;" -or $record -notmatch ';LicenseState=SL_LICENSING_STATUS_LICENSED(?:;|$)') { continue }
              if ($record -notmatch ';PartialProductKey=([A-Z0-9]{5})(?:;|$)') { continue }
              $key = $Matches[1].ToUpperInvariant()
              if (-not $history.ContainsKey($key)) {
                $channel = [regex]::Match($record, '(?i);ProductKeyType=([\w :_-]{1,40})(?:;|$)').Groups[1].Value
                $history[$key] = [ordered]@{ PartialProductKey = $key; ProductKeyChannel = $channel; FirstSeenAt = $at; LastSeenAt = $at }
              }
              if ($at -lt $history[$key].FirstSeenAt) { $history[$key].FirstSeenAt = $at }
              if ($at -gt $history[$key].LastSeenAt) { $history[$key].LastSeenAt = $at }
            }
          }
        }
      } catch {
        if ($_.FullyQualifiedErrorId -notlike 'NoMatchingEventsFound*') { $warnings += 'Không đọc được đầy đủ nhật ký Application của Windows.' }
      }
      [ordered]@{ Licenses = $licenses; KeyHistory = @($history.Values); Warnings = $warnings }
    }
    'domain.status' {
      $output = (& dsregcmd.exe /status | Out-String)
      [ordered]@{ AzureAdJoined = ($output -match 'AzureAdJoined\s*:\s*YES'); DomainJoined = ($output -match 'DomainJoined\s*:\s*YES'); WorkplaceJoined = ($output -match 'WorkplaceJoined\s*:\s*YES') }
    }
    'system.restorepoints' {
      @(Get-ComputerRestorePoint -ErrorAction SilentlyContinue | ForEach-Object { [ordered]@{ SequenceNumber = $_.SequenceNumber; Description = $_.Description; CreationTime = ([Management.ManagementDateTimeConverter]::ToDateTime($_.CreationTime)).ToUniversalTime().ToString('o') } })
    }
    'system.restorepoint' {
      Require-Admin
      $desc = Valid-Text $p.name
      $before = (@(Get-ComputerRestorePoint -ErrorAction SilentlyContinue) | Measure-Object SequenceNumber -Maximum).Maximum
      try { Checkpoint-Computer -Description $desc -RestorePointType MODIFY_SETTINGS -WarningAction SilentlyContinue }
      catch { throw ('Không tạo được điểm khôi phục (System Protection của ổ hệ thống có thể đang tắt): ' + $_.Exception.Message) }
      $after = (@(Get-ComputerRestorePoint -ErrorAction SilentlyContinue) | Measure-Object SequenceNumber -Maximum).Maximum
      # Windows lặng lẽ bỏ qua nếu đã có điểm khôi phục trong 24 giờ qua: không được báo "đã tạo".
      if ($null -eq $after -or ($null -ne $before -and $after -le $before)) { throw 'Windows bỏ qua yêu cầu: mỗi 24 giờ chỉ tạo được một điểm khôi phục (hoặc System Protection đang tắt).' }
      'Đã tạo điểm khôi phục.'
    }
    'system.backup' {
      Require-Admin
      if ($p.drive -notmatch '^[D-Z]:$' -or $p.drive -eq $env:SystemDrive) { throw 'Chọn ổ đĩa khác ổ Windows, ví dụ D:' }
      & wbadmin.exe start backup ('-backupTarget:' + $p.drive) ('-include:' + $env:SystemDrive) -allCritical -quiet | Out-Null
      if ($LASTEXITCODE -ne 0) { throw "wbadmin trả mã $LASTEXITCODE" }
      'Đã tạo backup image.'
    }
    'domain.check' {
      $name = Valid-Text $p.domain
      if ($name -notmatch '^[a-zA-Z0-9.-]+$') { throw 'Tên domain không hợp lệ.' }
      try { $srv = @(Resolve-DnsName -Name ('_ldap._tcp.dc._msdcs.' + $name) -Type SRV -ErrorAction Stop) }
      catch { throw "Không tìm thấy máy chủ domain $name (bản ghi SRV _ldap). Kiểm tra DNS của máy đang trỏ tới máy chủ domain." }
      [ordered]@{ Domain = $name; Records = @($srv | Where-Object { $_.NameTarget } | ForEach-Object { [ordered]@{ NameTarget = $_.NameTarget; Port = $_.Port } }) }
    }
    'domain.join' {
      Require-Admin
      $name = Valid-Text $p.domain
      if ($name -notmatch '^[a-zA-Z0-9.-]+$') { throw 'Tên domain không hợp lệ.' }
      try { $null = Resolve-DnsName ('_ldap._tcp.dc._msdcs.' + $name) -Type SRV -ErrorAction Stop }
      catch { throw "Không tìm thấy máy chủ domain $name (bản ghi SRV _ldap). Kiểm tra DNS của máy đang trỏ tới máy chủ domain." }
      $params = @{ DomainName = $name; Credential = (New-Credential $p.user); ErrorAction = 'Stop' }
      if ($p.ou) { $params.OUPath = [string]$p.ou }
      Add-Computer @params
      'Đã join domain. Khởi động lại để áp dụng.'
    }
    'domain.leave' {
      Require-Admin
      Remove-Computer -UnjoinDomainCredential (New-Credential $p.user) -WorkgroupName 'WORKGROUP' -Force
      'Đã rời domain. Khởi động lại để áp dụng.'
    }
    'system.sysprep' {
      Require-Admin
      if ($p.confirm -ne 'SYSPREP') { throw 'Cần nhập SYSPREP để xác nhận.' }
      Start-Process -FilePath ($env:SystemRoot + '\System32\Sysprep\sysprep.exe') -ArgumentList '/oobe /generalize /shutdown'
      'Sysprep đang chạy, Windows có thể tắt máy.'
    }
    'update.check' {
      Use-Web
      switch ([string]$p.provider) {
        'chrome' { Check-Chrome }
        'firefox' { Check-Firefox }
        'edge' { Check-Edge }
        'nvidia' { Check-Nvidia ([string]$p.id) }
        'vendor' { Check-Vendor ([string]$p.id) }
        'winget' {
          # Co the co nhieu ID ung vien, ngan cach bang '|': thu lan luot
          $ids = @(([string]$p.id) -split '\|' | Where-Object { $_ })
          if ($ids.Count -eq 0) { throw 'Thiếu ID winget.' }
          $out = $null; $lastError = $null
          foreach ($one in $ids) { if ($null -eq $out) { try { $out = Check-Winget $one ([string]$p.prefer) } catch { $lastError = $_.Exception.Message } } }
          if ($null -eq $out) { throw $(if ($lastError) { $lastError } else { 'Không tìm thấy bản cài trên winget.' }) }
          $out
        }
        default { throw 'Nguồn cập nhật không hợp lệ.' }
      }
    }
    'driver.scan' {
      # Driver phan cung dang chay (bo driver Microsoft co san); gom cac thiet bi dung chung 1 file INF + phien ban
      $classes = @('DISPLAY', 'NET', 'MEDIA', 'BLUETOOTH', 'SYSTEM', 'HDC', 'SCSIADAPTER', 'CAMERA', 'IMAGE', 'BIOMETRIC', 'USB')
      $ids = @{}
      Get-CimInstance Win32_PnPEntity -ErrorAction SilentlyContinue | ForEach-Object {
        if ($_.PNPDeviceID) { $ids[[string]$_.PNPDeviceID] = @(@($_.HardwareID) + @($_.CompatibleID) | Where-Object { $_ }) }
      }
      $drivers = @(Get-CimInstance Win32_PnPSignedDriver -ErrorAction SilentlyContinue | Where-Object {
        $_.DeviceName -and $_.DriverProviderName -and $_.DeviceClass -and ($classes -contains ([string]$_.DeviceClass).ToUpper()) -and
        ([string]$_.DriverProviderName) -notmatch '^(Microsoft|Windows)' })
      @($drivers | Group-Object { [string]$_.InfName + '|' + [string]$_.DriverVersion } | ForEach-Object {
        $first = $_.Group[0]
        $hw = @($_.Group | ForEach-Object { $ids[[string]$_.DeviceID] } | ForEach-Object { $_ } | Select-Object -Unique | Select-Object -First 60)
        [ordered]@{
          Name = [string]$first.DeviceName; Count = $_.Count; Class = ([string]$first.DeviceClass).ToUpper()
          Provider = [string]$first.DriverProviderName; Manufacturer = [string]$first.Manufacturer
          Version = [string]$first.DriverVersion; Date = $(if ($first.DriverDate) { ([datetime]$first.DriverDate).ToString('yyyy-MM-dd') } else { '' })
          Inf = [string]$first.InfName; HardwareIds = $hw
        }
      })
    }
    'driver.wu.search' {
      $wu = Wu-Session
      try { $found = $wu[1].Search("IsInstalled=0 and Type='Driver' and IsHidden=0") }
      catch { throw ('Không tìm được qua Windows Update: ' + $_.Exception.Message) }
      @(for ($i = 0; $i -lt $found.Updates.Count; $i++) {
        $u = $found.Updates.Item($i)
        [ordered]@{
          UpdateId = [string]$u.Identity.UpdateID; Title = [string]$u.Title; HardwareId = [string]$u.DriverHardwareID
          Model = [string]$u.DriverModel; Manufacturer = [string]$u.DriverManufacturer; Class = [string]$u.DriverClass
          Provider = [string]$u.DriverProvider; Date = $(try { ([datetime]$u.DriverVerDate).ToString('yyyy-MM-dd') } catch { '' })
          SizeMB = [math]::Round([double]$u.MaxDownloadSize / 1MB, 1)
        }
      })
    }
    'driver.wu.install' {
      Require-Admin
      $id = [string]$p.updateId
      if ($id -notmatch '^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$') { throw 'Mã bản cập nhật không hợp lệ.' }
      $wu = Wu-Session
      $found = $wu[1].Search("UpdateID='$id'")
      if ($found.Updates.Count -eq 0) { throw 'Windows Update không còn bản driver này (có thể đã được cài).' }
      $u = $found.Updates.Item(0)
      if (-not $u.EulaAccepted) { $u.AcceptEula() }
      $coll = New-Object -ComObject Microsoft.Update.UpdateColl
      [void]$coll.Add($u)
      $dl = $wu[0].CreateUpdateDownloader(); $dl.Updates = $coll
      $d = $dl.Download()
      if ($d.ResultCode -notin @(2, 3)) { throw ('Tải driver từ Windows Update thất bại (mã ' + $d.ResultCode + ').') }
      $inst = $wu[0].CreateUpdateInstaller(); $inst.Updates = $coll
      $r = $inst.Install()
      if ($r.ResultCode -notin @(2, 3)) { throw ('Cài driver thất bại (mã ' + $r.ResultCode + ', HRESULT 0x' + ('{0:X8}' -f $r.GetUpdateResult(0).HResult) + ').') }
      [ordered]@{ Message = ('Đã cài ' + $u.Title + $(if ($r.RebootRequired) { '. Cần khởi động lại Windows để hoàn tất.' } else { '.' })); RebootRequired = [bool]$r.RebootRequired }
    }
    'update.install' {
      $file = [string]$p.path; $root = [IO.Path]::GetFullPath([string]$p.folder)
      $full = [IO.Path]::GetFullPath($file)
      if (-not $full.StartsWith($root + '\', [StringComparison]::OrdinalIgnoreCase) -or -not (Test-Path -LiteralPath $full)) { throw 'Chỉ cài file nằm trong thư mục Updates.' }
      $ext = [IO.Path]::GetExtension($full).ToLower()
      $fromZip = $ext -eq '.zip'
      if ($ext -eq '.zip') {
        # Hang phat hanh dang .zip (TRCC, ASRock...): giai nen canh file roi chay bo cai ben trong
        if ([bool]$p.auto) { throw 'Bộ cài dạng .zip, cần cài tay.' }
        $dest = Join-Path (Split-Path $full -Parent) ([IO.Path]::GetFileNameWithoutExtension($full))
        if (Test-Path -LiteralPath $dest) { Remove-Item -LiteralPath $dest -Recurse -Force }
        Expand-Archive -LiteralPath $full -DestinationPath $dest -Force
        $pick = Pick-Installer $dest @('.exe', '.msi')
        if (-not $pick) { throw 'Trong file .zip không có bộ cài .exe / .msi.' }
        $full = $pick.FullName
        $ext = [IO.Path]::GetExtension($full).ToLower()
        # Không tự chạy bộ cài không có chữ ký số hợp lệ: người dùng tự kiểm tra rồi mở tay.
        $innerSig = Get-AuthenticodeSignature -LiteralPath $full
        if ($innerSig.Status -ne 'Valid') { throw ('Bộ cài trong ZIP (' + $pick.Name + ') không có chữ ký số hợp lệ (' + $innerSig.Status + '), app không tự chạy. File đã giải nén ở ' + $dest) }
      }
      if ($ext -notin @('.exe', '.msi')) { throw 'Chỉ tự cài file .exe / .msi.' }
      # Luu y: khong dung 'return' trong nhanh switch (no thoat ca script truoc khi ghi ket qua)
      $type = [string]$p.type
      if ($ext -eq '.msi') { $type = 'msi' }
      elseif (-not $type -and [IO.Path]::GetFileName($full) -match '(?i)^Firefox Setup') { $type = 'nullsoft' }
      # Bộ cài lấy từ ZIP luôn mở cho người dùng bấm tiếp, không cài im lặng.
      $silent = $(if ($fromZip) { $null } else { Silent-Args $type $full })
      if (-not $silent -and [bool]$p.auto) { throw 'Bộ cài này không có chế độ cài im lặng, cần cài tay.' }
      if (-not $silent) {
        Start-Process -FilePath $full
        [ordered]@{ Message = 'Bộ cài này không có chế độ cài im lặng đáng tin cậy, app đã mở bộ cài để bạn bấm tiếp.'; Running = $false; Interactive = $true }
      } else {
        # Start-AndWait: không treo khi bộ cài mở app ở cuối (Start-Process -Wait chờ cả app đó).
        if ($ext -eq '.msi') { $exit = Start-AndWait (Join-Path $env:SystemRoot 'System32\msiexec.exe') ('/i "' + $full + '" ' + $silent) }
        else { $exit = Start-AndWait $full $silent }
        if ($exit -notin @(0, 3010, 1641)) {
          $hint = switch ($exit) { 1603 { ' (lỗi cài đặt chung: thường do app đang chạy hoặc thiếu quyền Admin)' } 1618 { ' (đang có bộ cài khác chạy, đợi xong rồi thử lại)' } 1638 { ' (đã có bản khác cùng loại được cài)' } default { '' } }
          throw ('Bộ cài trả mã lỗi ' + $exit + $hint + '.')
        }
        $running = $false
        if ([string]$p.process -match '^[A-Za-z0-9_.+-]{1,40}$') { $running = [bool](Get-Process -Name ([string]$p.process) -ErrorAction SilentlyContinue) }
        $reboot = ($exit -in @(3010, 1641))
        [ordered]@{ Message = 'Đã cài xong.' + $(if ($reboot) { ' Cần khởi động lại Windows để hoàn tất.' } else { '' }); Running = $running; RebootRequired = $reboot }
      }
    }
    'font.install' {
      $source = [IO.Path]::GetFullPath([string]$p.path)
      $custom = [bool][string]$p.fontDir
      $fonts = $(if ($custom) { [string]$p.fontDir } else { Join-Path $env:WINDIR 'Fonts' })
      $key = $(if ([string]$p.registry) { [string]$p.registry } else { 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts' })
      $files = @(Get-ChildItem -LiteralPath $source -Recurse -File | Where-Object { @('.ttf', '.otf', '.ttc') -contains $_.Extension.ToLower() })
      if (-not $files.Count) { throw 'Không có file font (.ttf / .otf / .ttc).' }
      if (-not (Test-Path -LiteralPath $key)) { New-Item -Path $key -Force | Out-Null }
      if (-not $custom) {
        Add-Type -Namespace SAI -Name Fonts -MemberDefinition '[DllImport("gdi32.dll", CharSet = CharSet.Unicode)] public static extern int AddFontResource(string file); [DllImport("user32.dll")] public static extern System.IntPtr SendMessageTimeout(System.IntPtr h, uint m, System.IntPtr w, System.IntPtr l, uint f, uint t, out System.IntPtr r);'
      }
      $installed = 0; $existing = 0; $conflicts = 0; $failed = 0
      foreach ($f in $files) {
        try {
          $dest = Join-Path $fonts $f.Name
          if (Test-Path -LiteralPath $dest) {
            # Không ghi đè font đang có (có thể là font của Windows).
            if ((Get-FileHash -LiteralPath $dest).Hash -ne (Get-FileHash -LiteralPath $f.FullName).Hash) { $conflicts++; continue }
            $existing++
          } else { Copy-Item -LiteralPath $f.FullName -Destination $dest; $installed++ }
          $name = $f.BaseName + $(if ($f.Extension -ieq '.otf') { ' (OpenType)' } else { ' (TrueType)' })
          New-ItemProperty -LiteralPath $key -Name $name -Value $f.Name -PropertyType String -Force | Out-Null
          if (-not $custom) { [void][SAI.Fonts]::AddFontResource($dest) }
        } catch { $failed++ }
      }
      if ($failed -eq $files.Count) { throw 'Không cài được font nào (cần quyền Administrator).' }
      # Báo cho các app đang mở biết danh sách font đã đổi (WM_FONTCHANGE).
      if (-not $custom) { $r = [IntPtr]::Zero; [void][SAI.Fonts]::SendMessageTimeout([IntPtr]0xffff, 0x001D, [IntPtr]::Zero, [IntPtr]::Zero, 2, 1000, [ref]$r) }
      $message = 'Đã cài ' + $installed + ' font mới, ' + $existing + ' font đã có sẵn.'
      if ($conflicts) { $message += ' Giữ nguyên ' + $conflicts + ' font trùng tên nhưng khác nội dung.' }
      if ($failed) { $message += ' Lỗi ' + $failed + ' font.' }
      [ordered]@{ Message = $message; Installed = $installed; Existing = $existing; Conflicts = $conflicts; Failed = $failed }
    }
    'library.delete' {
      # Xoa han bo cai cua muc vua bi xoa khoi thu vien (nguoi dung da chon). Chi trong thu muc kho.
      $root = [IO.Path]::GetFullPath([string]$p.root).TrimEnd('\'); $path = [IO.Path]::GetFullPath([string]$p.path).TrimEnd('\')
      if (-not $path.StartsWith($root + '\', [StringComparison]::OrdinalIgnoreCase)) { throw 'Chỉ xóa bộ cài nằm trong thư mục kho.' }
      Remove-Tree $path
      $parent = [IO.Path]::GetDirectoryName($path)
      if ($parent -ine $root -and -not @(Get-ChildItem -LiteralPath $parent -Force).Count) { Remove-Item -LiteralPath $parent -Force -ErrorAction SilentlyContinue }
      [ordered]@{ Message = 'Đã xóa hẳn bộ cài.' }
    }
    'library.replace' {
      # Thay bo cai trong thu vien bang file moi tai ve (giu nguyen ten file de quy trinh/duong dan cu van dung); ban cu vao Thung rac
      $root = [IO.Path]::GetFullPath([string]$p.root); $updates = [IO.Path]::GetFullPath([string]$p.updates)
      $target = [IO.Path]::GetFullPath([string]$p.target); $source = [IO.Path]::GetFullPath([string]$p.source)
      if (-not $target.StartsWith($root.TrimEnd('\') + '\', [StringComparison]::OrdinalIgnoreCase)) { throw 'Bộ cài thư viện nằm ngoài thư mục kho.' }
      if (-not $source.StartsWith($updates.TrimEnd('\') + '\', [StringComparison]::OrdinalIgnoreCase) -or -not (Test-Path -LiteralPath $source)) { throw 'File mới phải nằm trong thư mục Updates.' }
      $targetExt = [IO.Path]::GetExtension($target).ToLower()
      $zipSource = $null; $extractDir = $null
      if ([IO.Path]::GetExtension($source).ToLower() -eq '.zip' -and $targetExt -in @('.exe', '.msi')) {
        # Hãng phát hành .zip (TRCC, ASRock): lấy bộ cài cùng loại bên trong ZIP để thay
        $zipSource = $source
        Write-Prog ([string]$p.progressPath) 'extract' 0 0 -Force
        $extractDir = Join-Path (Split-Path $source -Parent) ([IO.Path]::GetFileNameWithoutExtension($source) + '.lib-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
        Expand-Archive -LiteralPath $source -DestinationPath $extractDir -Force
        $pick = Pick-Installer $extractDir @($targetExt)
        if (-not $pick) { Remove-Item -LiteralPath $extractDir -Recurse -Force -ErrorAction SilentlyContinue; throw ('Trong file .zip không có bộ cài ' + $targetExt + ' để thay vào thư viện.') }
        $source = $pick.FullName
      }
      if ($targetExt -ne [IO.Path]::GetExtension($source).ToLower()) { throw 'Loại file mới khác bộ cài cũ, không thay.' }
      Write-Prog ([string]$p.progressPath) 'verify' 0 0 -Force
      $sig = Get-AuthenticodeSignature -LiteralPath $source
      if ($sig.Status -ne 'Valid' -and -not [bool]$p.hashChecked) {
        if ($extractDir) { Remove-Item -LiteralPath $extractDir -Recurse -Force -ErrorAction SilentlyContinue }
        throw $(if ($zipSource) { 'Bộ cài trong ZIP không có chữ ký số hợp lệ và hãng không công bố SHA256, không thay vào thư viện.' } else { 'File mới không có chữ ký số hợp lệ, không thay vào thư viện.' })
      }
      New-Item -ItemType Directory -Force -Path (Split-Path $target -Parent) | Out-Null
      $tmp = $target + '.new'
      try { [void](Copy-WithProgress $source $tmp ([string]$p.progressPath) 'copy') } catch { Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue; throw }
      $recycled = $false
      # Thay nguyên tử: đổi tên bản cũ → đưa bản mới vào → (lỗi thì trả bản cũ về) → bản cũ vào Thùng rác.
      # Tránh trường hợp bản cũ đã vào Thùng rác mà bản mới chưa vào được (mục thư viện trỏ vào file không tồn tại).
      $old = $null
      if (Test-Path -LiteralPath $target) {
        $old = $target + '.old-' + [guid]::NewGuid().ToString('N').Substring(0, 8)
        try { Move-Item -LiteralPath $target -Destination $old }
        catch { Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue; throw ('Bộ cài cũ trong thư viện đang bị khóa (đang chạy hoặc bị phần mềm diệt virus giữ), chưa thay: ' + $_.Exception.Message) }
      }
      try { Move-Item -LiteralPath $tmp -Destination $target }
      catch {
        if ($old) { Move-Item -LiteralPath $old -Destination $target -ErrorAction SilentlyContinue }
        Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue
        throw ('Không đưa được bộ cài mới vào thư viện, đã giữ bản cũ: ' + $_.Exception.Message)
      }
      if ($old) {
        try {
          Add-Type -AssemblyName Microsoft.VisualBasic
          [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($old, [Microsoft.VisualBasic.FileIO.UIOption]::OnlyErrorDialogs, [Microsoft.VisualBasic.FileIO.RecycleOption]::SendToRecycleBin)
          $recycled = $true
        } catch { }
      }
      Remove-Item -LiteralPath $source -Force -ErrorAction SilentlyContinue
      if ($extractDir) { Remove-Item -LiteralPath $extractDir -Recurse -Force -ErrorAction SilentlyContinue }
      if ($zipSource) { Remove-Item -LiteralPath $zipSource -Force -ErrorAction SilentlyContinue }
      [ordered]@{ Path = $target; Size = (Get-Item -LiteralPath $target).Length; Recycled = $recycled; Message = 'Đã thay bộ cài trong thư viện.' }
    }
    'update.cleanup' {
      # Xoa bo cai cu trong Updates\<App> (vao Thung rac), giu lai file 'keep' neu co
      $updates = [IO.Path]::GetFullPath([string]$p.updates); $folder = [IO.Path]::GetFullPath([string]$p.folder)
      if (-not $folder.StartsWith($updates.TrimEnd('\') + '\', [StringComparison]::OrdinalIgnoreCase)) { throw 'Chỉ dọn trong thư mục Updates.' }
      $keep = $(if ([string]$p.keep) { [IO.Path]::GetFullPath([string]$p.keep) } else { '' })
      $removed = 0
      if (Test-Path -LiteralPath $folder) {
        Add-Type -AssemblyName Microsoft.VisualBasic
        foreach ($f in @(Get-ChildItem -LiteralPath $folder -File -Force)) {
          if ($keep -and $f.FullName -ieq $keep) { continue }
          [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($f.FullName, [Microsoft.VisualBasic.FileIO.UIOption]::OnlyErrorDialogs, [Microsoft.VisualBasic.FileIO.RecycleOption]::SendToRecycleBin)
          $removed++
        }
        if (@(Get-ChildItem -LiteralPath $folder -Force).Count -eq 0) { Remove-Item -LiteralPath $folder -Force }
      }
      [ordered]@{ Removed = $removed }
    }
    'update.restart' {
      $name = [string]$p.process
      if ($name -notmatch '^[A-Za-z0-9_.+-]{1,40}$') { throw 'Tên tiến trình không hợp lệ.' }
      $procs = @(Get-Process -Name $name -ErrorAction SilentlyContinue)
      if ($procs.Count -eq 0) { [ordered]@{ Message = 'App đã đóng, lần mở tới sẽ dùng bản mới.' } } else {
      $exe = @($procs | Where-Object { $_.Path } | Select-Object -ExpandProperty Path)[0]
      foreach ($pr in $procs) { try { [void]$pr.CloseMainWindow() } catch {} }
      $deadline = (Get-Date).AddSeconds(15)
      while ((Get-Date) -lt $deadline -and @(Get-Process -Name $name -ErrorAction SilentlyContinue).Count -gt 0) { Start-Sleep -Milliseconds 500 }
      Get-Process -Name $name -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
      Start-Sleep -Seconds 2
      # Mở lại qua Explorer để app chạy bằng quyền người dùng thường, không kế thừa quyền Administrator của app này.
      if ($exe -and (Test-Path -LiteralPath $exe)) { Start-Process -FilePath (Join-Path $env:SystemRoot 'explorer.exe') -ArgumentList ('"' + $exe + '"') }
      [ordered]@{ Message = 'Đã khởi động lại, app đang chạy bản mới.' }
      }
    }
    'file.version' {
      # Phiên bản sản phẩm của bộ cài .exe (VersionInfo) / .msi (bảng Property) để so với bản mới.
      $installer = $null
      $out = @(foreach ($path in @($p.paths | Select-Object -First 500)) {
        $file = [string]$path; $version = ''
        try {
          if (Test-Path -LiteralPath $file -PathType Leaf) {
            $ext = [IO.Path]::GetExtension($file).ToLowerInvariant()
            if ($ext -eq '.exe') {
              $info = (Get-Item -LiteralPath $file).VersionInfo
              foreach ($raw in @($info.ProductVersion, $info.FileVersion)) {
                $m = [regex]::Match([string]$raw, '\d+(?:[.,]\d+){1,3}')
                if ($m.Success -and $m.Value -notmatch '^0+([.,]0+)*$') { $version = $m.Value.Replace(',', '.'); break }
              }
            } elseif ($ext -eq '.msi') {
              if (-not $installer) { $installer = New-Object -ComObject WindowsInstaller.Installer }
              $db = $installer.GetType().InvokeMember('OpenDatabase', 'InvokeMethod', $null, $installer, @($file, 0))
              $view = $db.GetType().InvokeMember('OpenView', 'InvokeMethod', $null, $db, @("SELECT Value FROM Property WHERE Property='ProductVersion'"))
              [void]$view.GetType().InvokeMember('Execute', 'InvokeMethod', $null, $view, $null)
              $rec = $view.GetType().InvokeMember('Fetch', 'InvokeMethod', $null, $view, $null)
              if ($rec) { $version = [string]$rec.GetType().InvokeMember('StringData', 'GetProperty', $null, $rec, @(1)) }
              [void]$view.GetType().InvokeMember('Close', 'InvokeMethod', $null, $view, $null)
              [void][Runtime.InteropServices.Marshal]::ReleaseComObject($view)
              [void][Runtime.InteropServices.Marshal]::ReleaseComObject($db)
            }
          }
        } catch { $version = '' }
        [ordered]@{ Path = $file; Version = $version.Trim() }
      })
      if ($installer) { [void][Runtime.InteropServices.Marshal]::ReleaseComObject($installer) }
      $out
    }
    'update.download' {
      Use-Web
      $url = [string]$p.url
      if ($url -notmatch '^https://') { throw 'Chỉ tải qua HTTPS.' }
      $name = [string]$p.fileName
      if ([string]::IsNullOrWhiteSpace($name) -or $name -match '[\\/:*?"<>|]') { throw 'Tên file không hợp lệ.' }
      $dir = Valid-Text ([string]$p.folder)
      New-Item -ItemType Directory -Force -Path $dir | Out-Null
      $target = Join-Path $dir $name
      $expected = [string]$p.sha256
      # Da tai dung file nay roi (khop SHA256, hoac ten co so phien ban + chu ky so hop le) -> dung lai, khong tai them ban trung
      $reuse = $false
      if (Test-Path -LiteralPath $target) {
        if ($expected) { $reuse = ((Get-FileHash -LiteralPath $target -Algorithm SHA256).Hash -eq $expected.ToUpper()) }
        # Không có SHA256: chỉ dùng lại khi tên file có số phiên bản (tên cố định như ChromeSetup.msi có thể là bản cũ).
        elseif ($name -match '\d+\.\d+') { $reuse = ((Get-AuthenticodeSignature -LiteralPath $target).Status -eq 'Valid') }
      }
      if ($reuse) {
        $sig = Get-AuthenticodeSignature -LiteralPath $target
        [ordered]@{ Path = $target; Size = (Get-Item -LiteralPath $target).Length; HashChecked = [bool]$expected; Reused = $true
          Signed = ($sig.Status -eq 'Valid'); Signer = $(if ($sig.SignerCertificate) { $sig.SignerCertificate.GetNameInfo('SimpleName', $false) } else { '' }) }
      } else {
      $part = $target + '.part'
      try { Download-WithProgress $url $part ([string]$p.progressPath) } catch { Remove-Item -LiteralPath $part -Force -ErrorAction SilentlyContinue; $e = $_.Exception; while ($e.InnerException) { $e = $e.InnerException }; throw ('Tải thất bại: ' + $e.Message) }
      Write-Prog ([string]$p.progressPath) 'verify' 0 0 -Force
      if ($expected) {
        $actual = (Get-FileHash -LiteralPath $part -Algorithm SHA256).Hash
        if ($actual -ne $expected.ToUpper()) { Remove-Item -LiteralPath $part -Force; throw 'File tải về sai mã SHA256 so với nguồn chính thức, đã xóa để an toàn.' }
      }
      if (Test-Path -LiteralPath $target) {
        $target = Join-Path $dir ([IO.Path]::GetFileNameWithoutExtension($name) + '_' + (Get-Date -Format 'yyyyMMdd-HHmmss') + [IO.Path]::GetExtension($name))
      }
      Move-Item -LiteralPath $part -Destination $target
      $sig = Get-AuthenticodeSignature -LiteralPath $target
      [ordered]@{
        Path = $target; Size = (Get-Item -LiteralPath $target).Length; HashChecked = [bool]$expected
        Signed = ($sig.Status -eq 'Valid'); Signer = $(if ($sig.SignerCertificate) { $sig.SignerCertificate.GetNameInfo('SimpleName', $false) } else { '' })
      }
      }
    }
    default { throw ('Operation không hỗ trợ: ' + $request.operation) }
  }
  @{ ok = $true; data = $result } | ConvertTo-Json -Depth 10 -Compress | Set-Content -LiteralPath $request.resultPath -Encoding UTF8
} catch {
  @{ ok = $false; error = $_.Exception.Message } | ConvertTo-Json -Compress | Set-Content -LiteralPath $request.resultPath -Encoding UTF8
  exit 1
}
