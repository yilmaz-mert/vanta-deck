# Installs (or repairs, or updates) the Windows service VantaDeckDpi.
#
# Runs elevated, once, behind one UAC prompt (installer.rs). The @...@ places
# are filled only with values Rust has parsed: base64, hex, a SID, one of two
# words. A fresh installation that fails is undone; the exit code says where.
# core/service_setup.ps1 stands before it.

$name = 'VantaDeckDpi'
$bin = $app + '\dpi'
$data = $shared + '\dpi'
$exe = $bin + '\vanta-dpi-service.exe'
$config = $data + '\config.json'

$files = @(
@FILES@
)
$configBytes = [Convert]::FromBase64String('@CONFIG@')
$mode = '@MODE@'
# The installing user may start, stop and query the service - not change or delete it.
$rights = '@SERVICE_SDDL@'

# The installing user may add files and read, change and delete them, but not run them.
$dataAcl = '@DATA_SDDL@'

$old = Get-Service -Name $name -ErrorAction SilentlyContinue

function Leave([int]$code) {
  if ($code -ne 0 -and -not $old) {
    & $sc delete $name | Out-Null
    foreach ($f in $files) { try { [IO.File]::Delete($bin + '\' + $f.Name) } catch { } }
    # Behind a link lies someone else's folder: nothing in it is ours to delete.
    $ours = $data, $shared
    try { if ([IO.Directory]::Exists($shared) -and (Test-Link $shared)) { $ours = @() } } catch { $ours = @() }
    try {
      if ($ours -and [IO.Directory]::Exists($data) -and -not (Test-Link $data)) {
        foreach ($f in [IO.Directory]::GetFiles($data)) { [IO.File]::Delete($f) }
      }
    } catch { }
    foreach ($d in @($bin, $app) + $ours) { try { [IO.Directory]::Delete($d, $false) } catch { } }
  }
  exit $code
}

# 1. A running service lets go of its files first.
if ($old) { try { Stop-Old $old 'vanta-dpi-service' } catch { Leave 18 } }

# 2. Program Files.
Copy-Programs

# 3. ProgramData: closed while the first config goes in, then opened to the user.
# The anchor keeps the folder from ever being empty: an empty one could be
# turned into a link by the user who may write to it.
try {
  Set-Folder $shared $sharedAcl
  Set-Folder $data $closedAcl
  [IO.File]::Delete($config)
  [IO.File]::WriteAllBytes($config, $configBytes)
  $anchor = $data + '\.vanta-deck'
  [IO.File]::Delete($anchor)
  [IO.File]::WriteAllBytes($anchor, [byte[]]@(0))
  $acl = New-Object Security.AccessControl.FileSecurity
  $acl.SetSecurityDescriptorSddlForm($anchorAcl)
  [IO.File]::SetAccessControl($anchor, $acl)
  Set-Folder $data $dataAcl
} catch { Leave 15 }

# 4. The service. Both paths are quoted; nothing in the line comes from outside.
$q = [string][char]34
$line = $q + $exe + $q + ' --service --config ' + $q + $config + $q
$about = 'Vanta Deck DPI engine. Runs only while started from Vanta Deck (or with Windows, if chosen there).'
try {
  if ($old) {
    $change = @{ PathName = $line; StartMode = $mode; ServiceType = [byte]16; ErrorControl = [byte]1; StartName = 'LocalSystem'; DisplayName = 'Vanta Deck DPI' }
    $result = Get-CimInstance -ClassName Win32_Service -Filter "Name='VantaDeckDpi'" | Invoke-CimMethod -MethodName Change -Arguments $change
    if ($result.ReturnValue -ne 0) { Leave 16 }
  } else {
    [void](New-Service -Name $name -BinaryPathName $line -DisplayName 'Vanta Deck DPI' -Description $about -StartupType $mode)
  }
  if ((Get-ItemProperty -LiteralPath ('HKLM:\SYSTEM\CurrentControlSet\Services\' + $name)).ImagePath -ne $line) { Leave 16 }
} catch { Leave 16 }
& $sc sdset $name $rights | Out-Null
if ($LASTEXITCODE -ne 0) { Leave 17 }
exit 0
