# Removes the Windows service VantaDeckDpi and both of its folders.
#
# Runs elevated, once, behind one UAC prompt (installer.rs). Fixed text; the
# one @...@ place is a list of program names written in the source.
#
# The kernel driver WinDivert is shared: whoever opened it first registered it,
# and every other tool uses that same driver. It is stopped only when it is the
# copy in our own folder AND no other program uses it.
$ErrorActionPreference = 'Stop'
$env:PSModulePath = $PSHOME + '\Modules'
$env:Path = [Environment]::SystemDirectory

$name = 'VantaDeckDpi'
$sc = [Environment]::SystemDirectory + '\sc.exe'
$app = [Environment]::GetFolderPath('ProgramFiles') + '\Vanta Deck'
$bin = $app + '\dpi'
$shared = [Environment]::GetFolderPath('CommonApplicationData') + '\Vanta Deck'
$data = $shared + '\dpi'
$driver = $bin + '\WinDivert64.sys'
$services = 'HKLM:\SYSTEM\CurrentControlSet\Services\'
$tools = @(@TOOLS@)

# 1. Our own service.
$old = Get-Service -Name $name -ErrorAction SilentlyContinue
if ($old) {
  try {
    if ($old.Status -ne 'Stopped') {
      if ($old.Status -ne 'StopPending') { $old.Stop() }
      $old.WaitForStatus('Stopped', [TimeSpan]::FromSeconds(20))
    }
  } catch { exit 18 }
  for ($i = 0; $i -lt 50 -and (Get-Process -Name 'vanta-dpi-service' -ErrorAction SilentlyContinue); $i++) { Start-Sleep -Milliseconds 100 }
  & $sc delete $name | Out-Null
  # 1072: already marked, goes with the last open handle.
  if ((0, 1060, 1072) -notcontains $LASTEXITCODE) { exit 16 }
}

# 2. The driver: only ours, and only when nobody else needs it.
function Test-DriverInUse {
  foreach ($p in Get-Process) {
    if ($tools -contains $p.ProcessName) { return $true }
    try { foreach ($m in $p.Modules) { if ($m.ModuleName -eq 'WinDivert.dll') { return $true } } } catch { }
  }
  return $false
}
$entry = Get-ItemProperty -LiteralPath ($services + 'WinDivert') -ErrorAction SilentlyContinue
if ($entry -and ([string]$entry.ImagePath).Replace('\??\', '') -eq $driver -and -not (Test-DriverInUse)) {
  & $sc stop WinDivert | Out-Null
  Start-Sleep -Milliseconds 500
}

# 3. Program Files. A driver that is still loaded keeps its file.
$left = $false
if ([IO.Directory]::Exists($bin)) {
  foreach ($file in [IO.Directory]::GetFiles($bin)) {
    for ($i = 0; $i -lt 10; $i++) {
      try { [IO.File]::Delete($file); break } catch { Start-Sleep -Milliseconds 200 }
    }
  }
  $rest = [IO.Directory]::GetFiles($bin)
  if ($rest.Count -eq 0) { try { [IO.Directory]::Delete($bin, $false) } catch { exit 12 } }
  elseif ($rest.Count -eq 1 -and $rest[0] -eq $driver) { $left = $true }
  else { exit 12 }
}

# 4. ProgramData: file by file, never through a link.
try {
  if ([IO.Directory]::Exists($data)) {
    if (-not ([IO.File]::GetAttributes($data) -band [IO.FileAttributes]::ReparsePoint)) {
      foreach ($file in [IO.Directory]::GetFiles($data)) { [IO.File]::Delete($file) }
    }
    [IO.Directory]::Delete($data, $false)
  }
} catch { exit 15 }

# Our parent folders, when nothing else is in them.
foreach ($d in $app, $shared) { try { [IO.Directory]::Delete($d, $false) } catch { } }
if ($left) { exit 40 }
exit 0
