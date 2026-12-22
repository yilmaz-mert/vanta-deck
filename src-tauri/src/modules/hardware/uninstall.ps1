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

$name = 'VantaDeckHw'
$bin = $app + '\hardware'
$data = $shared + '\hardware'
$settings = $data + '\config'

# 1. The service.
$old = Get-Service -Name $name -ErrorAction SilentlyContinue
if ($old) {
  try { Stop-Old $old 'vanta-hw-service' } catch { exit 18 }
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
  if (-not (Test-Link $path)) {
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
