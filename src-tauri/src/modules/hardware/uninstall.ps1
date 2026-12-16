# Removes the Windows service VantaDeckHw and both of its folders.
#
# Runs elevated, once, behind one UAC prompt (installer.rs). Fixed text, nothing
# is filled in. Stopping the service gives every fan back to the BIOS; when it
# does not stop, nothing is removed.
#
# The PawnIO driver is shared with other programs (FanControl, HWiNFO ...) and
# stays. Windows' own "Installed apps" removes it.
#
# Exit code 3010 is success too: a service that was killed left fans at its own
# speed in this session of Windows. The BIOS has them again after a restart.
$ErrorActionPreference = 'Stop'
$env:PSModulePath = $PSHOME + '\Modules'
$env:Path = [Environment]::SystemDirectory

$name = 'VantaDeckHw'
$sc = [Environment]::SystemDirectory + '\sc.exe'
$app = [Environment]::GetFolderPath('ProgramFiles') + '\Vanta Deck'
$bin = $app + '\hardware'
$shared = [Environment]::GetFolderPath('CommonApplicationData') + '\Vanta Deck'
$data = $shared + '\hardware'
$settings = $data + '\config'

# 1. The service.
$old = Get-Service -Name $name -ErrorAction SilentlyContinue
if ($old) {
  try {
    if ($old.Status -ne 'Stopped') {
      if ($old.Status -ne 'StopPending') { $old.Stop() }
      $old.WaitForStatus('Stopped', [TimeSpan]::FromSeconds(20))
    }
  } catch { exit 18 }
  for ($i = 0; $i -lt 50 -and (Get-Process -Name 'vanta-hw-service' -ErrorAction SilentlyContinue); $i++) { Start-Sleep -Milliseconds 100 }
  & $sc delete $name | Out-Null
  # 1072: already marked, goes with the last open handle.
  if ((0, 1060, 1072) -notcontains $LASTEXITCODE) { exit 16 }
}

# A stopped service has set "active" back to false, unless it was killed.
$restart = $false
try {
  $backup = [IO.File]::ReadAllText($data + '\bios-backup.json') | ConvertFrom-Json
  $boot = (Get-ItemProperty -LiteralPath 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management\PrefetchParameters' -ErrorAction SilentlyContinue).BootId
  $restart = $backup.active -and ($null -eq $backup.bootId -or $null -eq $boot -or $backup.bootId -eq $boot)
} catch { }

# File by file, never through a link.
function Remove-Folder([string]$path) {
  if (-not [IO.Directory]::Exists($path)) { return }
  if (-not ([IO.File]::GetAttributes($path) -band [IO.FileAttributes]::ReparsePoint)) {
    foreach ($file in [IO.Directory]::GetFiles($path)) {
      for ($i = 0; ; $i++) {
        try { [IO.File]::Delete($file); break } catch { if ($i -ge 10) { throw }; Start-Sleep -Milliseconds 200 }
      }
    }
  }
  [IO.Directory]::Delete($path, $false)
}

# 2. Program Files, then ProgramData.
try { Remove-Folder $bin } catch { exit 12 }
try { Remove-Folder $settings; Remove-Folder $data } catch { exit 15 }

# Our parent folders, when nothing else is in them.
foreach ($d in $app, $shared) { try { [IO.Directory]::Delete($d, $false) } catch { } }
if ($restart) { exit 3010 }
exit 0
