param([Parameter(Mandatory = $true)][string]$ConfigPath)
# Install engine for one library item (Software Auto Installer 21, embedded in the Rust EXE).
# Writes progress.json while running and result.json at the end.
$ErrorActionPreference = 'Stop'
$c = Get-Content -LiteralPath $ConfigPath -Raw -Encoding UTF8 | ConvertFrom-Json
$key = [string]$env:SAI_LICENSE_KEY
$env:SAI_LICENSE_KEY = $null
$root = Split-Path -Parent $ConfigPath
$script:reboot = $false
$script:exitCode = $null

# Ghi nhật ký / tiến độ không bao giờ được làm hỏng một lần cài thành công (file bị phần mềm diệt virus khóa tạm...).
function Log([string]$text) {
  try { Add-Content -LiteralPath $c.LogPath -Value ('[{0}] {1}' -f (Get-Date -Format 'HH:mm:ss'), $text) -Encoding UTF8 } catch { }
}

function Set-Progress([int]$percent, [string]$stage) {
  if (-not $c.ProgressPath) { return }
  try {
    $value = [Math]::Max(0, [Math]::Min(100, $percent))
    $temp = [string]$c.ProgressPath + '.tmp'
    @{ percent = $value; stage = $stage; updated = (Get-Date).ToString('o') } | ConvertTo-Json | Set-Content -LiteralPath $temp -Encoding UTF8
    Move-Item -LiteralPath $temp -Destination $c.ProgressPath -Force
  } catch { }
}

# Tham số bộ cài có thể chứa serial do người dùng nhập (PIDKEY=, /SERIAL=...): che trước khi ghi nhật ký.
function Hide-Secrets([string]$text) {
  return ($text -replace '(?i)\b(PIDKEY|SERIAL|SERIALNUMBER|PRODUCTKEY|LICENSEKEY|KEY|PASSWORD|PWD)(\s*[=:]\s*)("[^"]*"|\S+)', '$1$2***')
}

function Check-Cancel {
  if (Test-Path -LiteralPath $c.CancelPath) { throw 'Đã hủy. Installer đang chạy không bị kill; kiểm tra cửa sổ cài trước khi tiếp tục.' }
}

function Expand-Value([string]$value) {
  $v = $value.Replace('{InstallDir}', [string]$c.InstallDirectory).Replace('{Desktop}', [Environment]::GetFolderPath('Desktop')).Replace('{AppDir}', [string]$c.Base)
  if ($value.Contains('{InstallDir}') -and -not $c.InstallDirectory) { throw 'Chưa chọn thư mục cài đặt.' }
  return [Environment]::ExpandEnvironmentVariables($v)
}

function Start-Wait([string]$file, [string]$arguments, [string]$working) {
  Check-Cancel
  $psi = New-Object Diagnostics.ProcessStartInfo
  $psi.FileName = $file
  $psi.Arguments = $arguments
  $psi.UseShellExecute = $true   # lets UAC elevate installers that require admin
  if ($working) { $psi.WorkingDirectory = $working }
  Log ('Chạy: ' + $file + ' ' + (Hide-Secrets $arguments))
  $process = [Diagnostics.Process]::Start($psi)
  if ($null -eq $process) { throw ('Windows không tạo tiến trình mới cho ' + $file + ' (file có thể đã được mở bằng một chương trình đang chạy).') }
  $deadline = (Get-Date).AddSeconds([int]$c.TimeoutSeconds)
  while (-not $process.WaitForExit(250)) {
    Check-Cancel
    if ((Get-Date) -gt $deadline) { throw 'Hết thời gian chờ; installer không bị tắt cưỡng bức.' }
  }
  $code = $process.ExitCode
  $script:exitCode = $code
  Log ('Mã thoát: ' + $code)
  if ($code -notin @(0, 3010, 1641)) {
    $hint = switch ($code) {
      1602 { ' (người dùng đã hủy)' }
      1603 { ' (lỗi nghiêm trọng khi cài MSI — xem msi.log)' }
      1618 { ' (một bộ cài MSI khác đang chạy)' }
      1638 { ' (đã có phiên bản khác của sản phẩm)' }
      740 { ' (cần quyền Administrator)' }
      default { '' }
    }
    throw "Tiến trình trả mã lỗi $code$hint"
  }
  if ($code -in @(3010, 1641)) { $script:reboot = $true }
  return $code
}

function Replay([string]$file, [string]$arguments, $steps, [string]$stage) {
  Check-Cancel
  $replayer = Join-Path $c.Runtime 'Replay-Installer.ps1'
  if (-not (Test-Path -LiteralPath $replayer)) { throw ('Thiếu ' + $replayer + '. Copy thư mục runtime (FlaUI) vào cạnh EXE.') }
  $rc = @{
    LaunchFile = $file; LaunchArguments = $arguments; WorkingDirectory = (Split-Path -Parent $file); Steps = @($steps)
    ResultPath = (Join-Path $root ($stage + '-result.json')); LogPath = $c.LogPath; CancelPath = $c.CancelPath
    TimeoutSeconds = $c.TimeoutSeconds; DoNotWaitForExit = ($stage -eq 'activation')
  }
  if ($stage -eq 'activation' -and $c.KeySource -eq 'Generator' -and $c.GeneratorStage -eq 'AfterLaunch') {
    $rc.GeneratorPath = $c.GeneratorPath; $rc.GeneratorArguments = $c.GeneratorArguments; $rc.GeneratorOutputFile = $c.GeneratorOutputFile
  }
  $rcPath = Join-Path $root ($stage + '-config.json')
  $rc | ConvertTo-Json -Depth 40 | Set-Content -LiteralPath $rcPath -Encoding UTF8
  $env:SAI_LICENSE_KEY = $key
  try { & $replayer -ConfigPath $rcPath } finally { $env:SAI_LICENSE_KEY = $null }
  if (-not (Test-Path -LiteralPath $rc.ResultPath)) { throw 'Trình phát lại thao tác dừng mà không ghi kết quả; xem nhật ký run.log.' }
  $r = Get-Content -LiteralPath $rc.ResultPath -Raw -Encoding UTF8 | ConvertFrom-Json
  if (-not $r.Success) { throw $(if ($r.Error) { [string]$r.Error } else { 'Phát lại thao tác thất bại không rõ lý do; xem nhật ký run.log.' }) }
  if ($r.ExitCode -in @(3010, 1641)) { $script:reboot = $true }
  $script:exitCode = $r.ExitCode
}

# EXE chính của app portable: ưu tiên tên giống tên app, rồi EXE duy nhất ở thư mục gốc, rồi EXE lớn nhất (bỏ qua trình gỡ/cập nhật).
function Find-PortableExe([string]$dir) {
  if (-not (Test-Path -LiteralPath $dir -PathType Container)) { return $null }
  $skip = '(?i)unins|uninstall|setup|install|update|updater|crash|report|helper|redist|vcredist|dotnet'
  $all = @(Get-ChildItem -LiteralPath $dir -Filter *.exe -File -Recurse -Depth 2 -ErrorAction SilentlyContinue | Where-Object { $_.Name -notmatch $skip })
  if ($all.Count -eq 0) { return $null }
  $words = @(([string]$c.ShortcutName + ' ' + [string]$c.AppName).ToLowerInvariant() -split '[^a-z0-9]+' | Where-Object { $_.Length -ge 3 })
  $named = @($all | Where-Object { $n = $_.BaseName.ToLowerInvariant(); @($words | Where-Object { $n.Contains($_) }).Count -gt 0 } | Sort-Object { $_.FullName.Split('\').Count }, { -$_.Length })
  if ($named.Count) { return $named[0].FullName }
  $top = @($all | Where-Object { $_.DirectoryName -eq $dir })
  if ($top.Count -eq 1) { return $top[0].FullName }
  return (@($all | Sort-Object Length -Descending)[0]).FullName
}

function Install-PortableArchive([string]$file) {
  if (-not $c.InstallDirectory) { throw 'ZIP portable cần thư mục cài đích (đặt trong Quy trình).' }
  $dest = [IO.Path]::GetFullPath((Expand-Value $c.InstallDirectory)).TrimEnd('\')
  # Cài lại / lên bản mới: bản cũ được đưa vào Thùng rác sau khi giải nén bản mới xong (lỗi giữa chừng thì bản cũ còn nguyên).
  $replaceOld = Test-Path -LiteralPath $dest
  if ($replaceOld -and -not (Test-Path -LiteralPath $dest -PathType Container)) { throw ('Đích portable là một file, không phải thư mục: ' + $dest) }
  $parent = [IO.Path]::GetDirectoryName($dest)
  if (-not $parent) { throw 'Chọn thư mục con để giải nén ZIP.' }
  # Không bao giờ thay cả một thư mục của Windows / người dùng.
  foreach ($special in 'Windows', 'ProgramFiles', 'ProgramFilesX86', 'CommonApplicationData', 'UserProfile', 'DesktopDirectory', 'MyDocuments', 'LocalApplicationData', 'ApplicationData') {
    $folder = [Environment]::GetFolderPath($special)
    if ($folder -and $dest -ieq $folder.TrimEnd('\')) { throw ('Chọn thư mục con để giải nén ZIP, không dùng trực tiếp ' + $dest) }
  }
  $marker = '.sai-portable'
  $stageName = [IO.Path]::GetFileName($dest) + '.extract-' + [guid]::NewGuid().ToString('N')
  $stage = [IO.Path]::Combine($parent, $stageName)
  $prefix = $stage + '\'
  Add-Type -AssemblyName System.IO.Compression.FileSystem
  $zip = [IO.Compression.ZipFile]::OpenRead($file)
  $owned = $false
  try {
    if (-not $zip.Entries.Count) { throw 'ZIP trống.' }
    $null = [IO.Directory]::CreateDirectory($parent)
    $null = New-Item -ItemType Directory -Path $stage -ErrorAction Stop
    $owned = $true
    $roots = @{}
    $buffer = New-Object byte[] (1024 * 1024)
    [long]$total = 0
    foreach ($entry in $zip.Entries) { $total += $entry.Length }
    [long]$copied = 0
    $lastPercent = 15
    foreach ($entry in $zip.Entries) {
      Check-Cancel
      $name = $entry.FullName.Replace('/', '\')
      while ($name.StartsWith('.\')) { $name = $name.Substring(2) }
      if (-not $name) { continue }
      $parts = $name.TrimEnd('\').Split('\')
      if ([IO.Path]::IsPathRooted($name) -or $name.Contains(':')) { throw 'ZIP chứa đường dẫn không an toàn.' }
      foreach ($part in $parts) {
        if (-not $part -or $part -match '[. ]$|^(CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9])(?:\.|$)') { throw 'Tên trong ZIP không hợp lệ trên Windows.' }
      }
      $target = [IO.Path]::GetFullPath([IO.Path]::Combine($stage, $name))
      if (-not $target.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase)) { throw 'Đường dẫn ZIP vượt ngoài thư mục đích.' }
      $roots[$parts[0]] = $true
      if ($name.EndsWith('\')) { $null = [IO.Directory]::CreateDirectory($target); continue }
      $null = [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($target))
      $source = $entry.Open()
      try {
        $output = [IO.File]::Open($target, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::None)
        try {
          [long]$size = 0
          while (($n = $source.Read($buffer, 0, $buffer.Length)) -gt 0) {
            Check-Cancel
            $output.Write($buffer, 0, $n)
            $size += $n; $copied += $n
            $percent = 15 + [int](50 * $copied / [Math]::Max([long]1, $total))
            if ($percent -gt $lastPercent) { Set-Progress $percent 'Đang giải nén ZIP'; $lastPercent = $percent }
          }
          if ($size -ne $entry.Length) { throw 'File giải nén không đủ dữ liệu.' }
        } finally { $output.Dispose() }
      } finally { $source.Dispose() }
      [IO.File]::SetLastWriteTimeUtc($target, $entry.LastWriteTime.UtcDateTime)
    }
    Check-Cancel
    $content = $stage
    if ($c.StripSingleRoot -and $roots.Count -eq 1) {
      $single = Join-Path $stage (@($roots.Keys)[0])
      if ([IO.Directory]::Exists($single)) { $content = $single }
    }
    $old = $null
    if ($replaceOld) {
      # Chỉ thay thư mục do app giải nén (có file đánh dấu), hoặc mọi thứ trong đó đều có trong ZIP mới.
      if (-not [IO.File]::Exists([IO.Path]::Combine($dest, $marker))) {
        $foreign = @(Get-ChildItem -LiteralPath $dest -Force | Where-Object { -not (Test-Path -LiteralPath ([IO.Path]::Combine($content, $_.Name))) })
        if ($foreign.Count) { throw ('Thư mục đã có file không thuộc ứng dụng này (vd. ' + $foreign[0].Name + '), không thay: ' + $dest + '. Đổi thư mục cài hoặc dọn thư mục rồi cài lại.') }
      }
      # Đổi tên bản cũ trước: app đang mở thì dừng ngay, bản cũ còn nguyên.
      $old = $dest + '.old-' + [guid]::NewGuid().ToString('N').Substring(0, 8)
      try { [IO.Directory]::Move($dest, $old) }
      catch { throw ('Không thay được bản cũ (ứng dụng đang mở?), đã giữ nguyên: ' + $_.Exception.Message) }
    }
    try {
      [IO.File]::WriteAllText([IO.Path]::Combine($content, $marker), 'Software Auto Installer')
      [IO.Directory]::Move($content, $dest)
    } catch {
      if ($old) { [IO.Directory]::Move($old, $dest) }
      throw
    }
    Log ('Đã giải nén portable vào ' + $dest)
    if ($old) {
      try {
        Add-Type -AssemblyName Microsoft.VisualBasic
        [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory($old, [Microsoft.VisualBasic.FileIO.UIOption]::OnlyErrorDialogs, [Microsoft.VisualBasic.FileIO.RecycleOption]::SendToRecycleBin)
        Log ('Đã đưa bản portable cũ vào Thùng rác: ' + $old)
      } catch { Log ('Chưa đưa được bản cũ vào Thùng rác, còn ở: ' + $old) }
    }
  } finally {
    $zip.Dispose()
    if ($owned -and [IO.Directory]::Exists($stage)) {
      $pending = Get-Item -LiteralPath $stage -Force
      if ($pending.Parent.FullName -eq $parent -and $pending.Name -eq $stageName -and -not ($pending.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        Remove-Item -LiteralPath $pending.FullName -Recurse -Force -ErrorAction Stop
      }
    }
  }
}

function New-Shortcut([string]$target, [string]$shortcut) {
  if ([IO.Path]::GetExtension($shortcut) -ine '.lnk') { throw 'Shortcut phải là .lnk' }
  $shell = New-Object -ComObject WScript.Shell
  $link = $shell.CreateShortcut($shortcut)
  $link.TargetPath = $target
  $link.WorkingDirectory = Split-Path -Parent $target
  $link.Save()
}

try {
  Set-Progress 2 'Đang chuẩn bị môi trường'
  Check-Cancel
  $automatic = $c.Mode -eq 'Auto'
  if ($automatic -and $c.KeySource -eq 'Generator' -and $c.GeneratorStage -ne 'AfterLaunch') {
    if (-not $c.GeneratorPath -or -not (Test-Path -LiteralPath $c.GeneratorPath -PathType Leaf)) { throw 'Thiếu công cụ cấp license đã cấu hình.' }
    Log 'Đang chạy công cụ cấp license do người dùng cấu hình.'
    $null = Start-Wait $c.GeneratorPath $c.GeneratorArguments (Split-Path -Parent $c.GeneratorPath)
    if (-not $c.GeneratorOutputFile) { throw 'Cấu hình file text đầu ra của công cụ license.' }
    $key = (Get-Content -LiteralPath $c.GeneratorOutputFile -Raw -Encoding UTF8).Trim()
  }

  Set-Progress 10 'Đã chuẩn bị bộ cài'
  $file = Expand-Value $c.LaunchFile
  $argsText = if ($automatic) { [string]$c.LaunchArguments } else { '' }
  if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { throw ('Thiếu bộ cài: ' + $file) }
  Log ('Bắt đầu: ' + $c.AppName + ' · ' + $c.Mode)
  Set-Progress 15 'Đang chạy bộ cài'
  $extension = [IO.Path]::GetExtension($file).ToLowerInvariant()

  if ($extension -eq '.zip') {
    Install-PortableArchive $file
    if (-not $c.LaunchPath) {
      $exe = Find-PortableExe ([IO.Path]::GetFullPath((Expand-Value $c.InstallDirectory)))
      if ($exe) { $c.LaunchPath = $exe; Log ('EXE mở app: ' + $exe) } else { Log 'Không tìm thấy EXE chính trong ZIP, bỏ qua shortcut.' }
    }
  } elseif ($extension -in @('.msix', '.appx', '.msixbundle', '.appxbundle')) {
    Add-AppxPackage -Path $file -ErrorAction Stop
    Log 'Đã cài gói MSIX/APPX.'
  } else {
    if ($extension -eq '.msi') {
      $msiLog = Join-Path $root 'msi.log'
      $argsText = '/i "' + $file + '" /l*v "' + $msiLog + '" ' + $argsText
      $file = Join-Path $env:SystemRoot 'System32\msiexec.exe'
    }
    if ($automatic -and @($c.AutomationSteps).Count -gt 0) { Replay $file $argsText $c.AutomationSteps 'install' }
    else { $null = Start-Wait $file $argsText $c.WorkingDirectory }
  }

  Set-Progress 70 'Đã hoàn tất bộ cài'
  Check-Cancel
  $allActions = @()
  if ($automatic) { $allActions = @($c.PostInstallActions | Where-Object { $_ }) }
  $actionIndex = 0
  foreach ($a in $allActions) {
    Check-Cancel
    Log ('Hậu cài: ' + $a.Mode)
    switch ($a.Mode) {
      { $_ -in @('CopyAfterInstall', 'CopyFile', 'CopyDirectory') } {
        $source = Expand-Value $a.SourcePath
        $dest = Expand-Value $a.Destination
        if (-not [IO.Path]::IsPathRooted($dest)) { throw 'Đích copy phải là đường dẫn tuyệt đối hoặc {InstallDir}.' }
        New-Item -ItemType Directory -Path $dest -Force | Out-Null
        $target = Join-Path $dest (Split-Path -Leaf $source)
        if (Test-Path -LiteralPath $target) {
          if (-not $a.Overwrite) { throw ('Đích đã tồn tại: ' + $target) }
          Copy-Item -LiteralPath $target -Destination ($target + '.SAI-backup-' + (Get-Date -Format 'yyyyMMddHHmmssfff')) -Recurse -ErrorAction Stop
        }
        Copy-Item -LiteralPath $source -Destination $dest -Recurse -Force -ErrorAction Stop
      }
      'ImportRegistryFile' {
        $f = Expand-Value $a.SourcePath
        if ([IO.Path]::GetExtension($f) -ine '.reg') { throw 'Chỉ import file .reg.' }
        $null = Start-Wait (Join-Path $env:SystemRoot 'System32\reg.exe') ('import "' + $f + '"') $root
      }
      'Run' {
        $f = Expand-Value $a.Target
        $null = Start-Wait $f ([string]$a.Arguments) (Split-Path -Parent $f)
      }
      'CreateShortcut' {
        $target = Expand-Value $a.Target
        $shortcut = if ($a.ShortcutPath) { Expand-Value $a.ShortcutPath } else { Join-Path ([Environment]::GetFolderPath('Desktop')) ($c.AppName + '.lnk') }
        New-Shortcut $target $shortcut
      }
      default { throw ('Loại hậu cài không hỗ trợ: ' + $a.Mode) }
    }
    $actionIndex++
    Set-Progress (70 + [Math]::Floor(15 * $actionIndex / [Math]::Max(1, $allActions.Count))) ('Hậu cài ' + $actionIndex + '/' + $allActions.Count)
  }

  Set-Progress 90 'Đang kiểm tra ứng dụng sau cài'
  if ($c.LaunchPath -and ($automatic -or $c.CreateShortcut -or $c.LaunchAfterInstall)) {
    # Thủ công: người dùng có thể đã chọn thư mục cài khác trong bộ cài → thiếu file mở app chỉ bỏ qua shortcut/mở app,
    # không biến một lần cài thành công thành lỗi. Tự động: vẫn là lỗi (quy trình cần file này).
    $launch = $null
    try { $launch = Expand-Value $c.LaunchPath } catch { if ($automatic) { throw } }
    if (-not $launch -or -not (Test-Path -LiteralPath $launch -PathType Leaf)) {
      if ($automatic) { throw ('Không tìm thấy file mở app: ' + $launch) }
      Log ('Bỏ qua mở app / shortcut: không thấy ' + $(if ($launch) { $launch } else { $c.LaunchPath }))
    } else {
    if ($automatic -and @($c.AfterLaunchSteps).Count -gt 0) {
      Replay $launch ([string]$c.LaunchArgumentsAfterInstall) $c.AfterLaunchSteps 'activation'
    } elseif ($c.LaunchAfterInstall) {
      $psi = New-Object Diagnostics.ProcessStartInfo
      $psi.FileName = $launch; $psi.UseShellExecute = $true
      if ($automatic) { $psi.Arguments = [string]$c.LaunchArgumentsAfterInstall }
      [void][Diagnostics.Process]::Start($psi)
    }
    if ($c.CreateShortcut) {
      $safeName = ($(if ($c.ShortcutName) { [string]$c.ShortcutName } else { [string]$c.AppName }) -replace '[<>:"/\\|?*]', '_')
      New-Shortcut $launch (Join-Path ([Environment]::GetFolderPath('Desktop')) ($safeName + '.lnk'))
    }
    }
  } elseif ($c.CreateShortcut) {
    Log 'Bỏ qua shortcut: chưa cấu hình EXE mở app.'
  }

  Set-Progress 98 'Đang hoàn tất kiểm tra'
  Log 'Hoàn tất quy trình.'
  $message = if ($script:reboot) { 'Đã hoàn tất cài đặt · cần khởi động lại Windows.' } else { 'Đã hoàn tất cài đặt và hậu cài.' }
  Set-Progress 100 'Hoàn tất 100%'
  @{ ok = $true; message = $message; rebootRequired = $script:reboot; exitCode = $script:exitCode } | ConvertTo-Json | Set-Content -LiteralPath $c.ResultPath -Encoding UTF8
} catch {
  $msg = $_.Exception.Message
  # Ghi kết quả trước nhật ký: nhật ký lỗi không được làm mất lý do thật.
  try { @{ ok = $false; error = $msg; exitCode = $script:exitCode } | ConvertTo-Json | Set-Content -LiteralPath $c.ResultPath -Encoding UTF8 } catch { }
  Log $msg
  exit 1
}
