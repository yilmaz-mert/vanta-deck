# Installs (or repairs, or updates) the Windows service VantaDeckDpi.
#
# Runs elevated, once, behind one UAC prompt (installer.rs). The @...@ places
# are filled only with values Rust has parsed: base64, hex, a SID, one of two
# words. A fresh installation that fails is undone; the exit code says where.
$ErrorActionPreference = 'Stop'
# A user's own modules and programs must not be found here.
$env:PSModulePath = $PSHOME + '\Modules'
$env:Path = [Environment]::SystemDirectory

$name = 'VantaDeckDpi'
$utf8 = [Text.Encoding]::UTF8
$sc = [Environment]::SystemDirectory + '\sc.exe'
$app = [Environment]::GetFolderPath('ProgramFiles') + '\Vanta Deck'
$bin = $app + '\dpi'
$shared = [Environment]::GetFolderPath('CommonApplicationData') + '\Vanta Deck'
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

# SYSTEM and administrators only; everyone may read and run what is in Program Files.
$binAcl = 'O:BAG:SYD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)'
$sharedAcl = 'O:BAG:SYD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;;0x1200a9;;;BU)'
$closedAcl = 'O:BAG:SYD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)'
# The installing user may add files and read, change and delete them, but not run them.
$dataAcl = '@DATA_SDDL@'
$anchorAcl = 'O:BAG:SYD:P(A;;FA;;;SY)(A;;FA;;;BA)'

$old = Get-Service -Name $name -ErrorAction SilentlyContinue

function Leave([int]$code) {
  if ($code -ne 0 -and -not $old) {
    & $sc delete $name | Out-Null
    foreach ($f in $files) { try { [IO.File]::Delete($bin + '\' + $f.Name) } catch { } }
    # Behind a link lies someone else's folder: nothing in it is ours to delete.
    $ours = $data, $shared
    try { if ([IO.Directory]::Exists($shared) -and ([IO.File]::GetAttributes($shared) -band [IO.FileAttributes]::ReparsePoint)) { $ours = @() } } catch { $ours = @() }
    try {
      if ($ours -and [IO.Directory]::Exists($data) -and -not ([IO.File]::GetAttributes($data) -band [IO.FileAttributes]::ReparsePoint)) {
        foreach ($f in [IO.Directory]::GetFiles($data)) { [IO.File]::Delete($f) }
      }
    } catch { }
    foreach ($d in @($bin, $app) + $ours) { try { [IO.Directory]::Delete($d, $false) } catch { } }
  }
  exit $code
}

# An antivirus refused a file: "virus infected", "virus deleted", or no access
# for an administrator to a file just made in a folder of administrators.
function Test-Blocked($err) {
  while ($err) {
    if ((-2147024671, -2147024670) -contains $err.HResult -or $err -is [UnauthorizedAccessException]) { return $true }
    $err = $err.InnerException
  }
  return $false
}

function Get-Sha256([string]$path) {
  if (-not [IO.File]::Exists($path)) { return '' }
  $stream = [IO.File]::OpenRead($path)
  try { return [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($stream)).Replace('-', '').ToLowerInvariant() }
  finally { $stream.Dispose() }
}

# A link in the place of a folder would lead everything below it elsewhere.
function Set-Folder([string]$path, [string]$sddl) {
  if ([IO.Directory]::Exists($path) -and ([IO.File]::GetAttributes($path) -band [IO.FileAttributes]::ReparsePoint)) { throw 'a link' }
  if (-not $sddl) { [void][IO.Directory]::CreateDirectory($path); return }
  $acl = New-Object Security.AccessControl.DirectorySecurity
  $acl.SetSecurityDescriptorSddlForm($sddl)
  if ([IO.Directory]::Exists($path)) { [IO.Directory]::SetAccessControl($path, $acl) } else { [void][IO.Directory]::CreateDirectory($path, $acl) }
}

# 1. A running service lets go of its files first.
if ($old) {
  try {
    if ($old.Status -ne 'Stopped') {
      if ($old.Status -ne 'StopPending') { $old.Stop() }
      $old.WaitForStatus('Stopped', [TimeSpan]::FromSeconds(20))
    }
  } catch { Leave 18 }
  for ($i = 0; $i -lt 50 -and (Get-Process -Name 'vanta-dpi-service' -ErrorAction SilentlyContinue); $i++) { Start-Sleep -Milliseconds 100 }
}

# 2. Program Files: copied, then checked where no one else can change them.
try { Set-Folder $app ''; Set-Folder $bin $binAcl } catch { Leave 11 }
foreach ($f in $files) {
  $to = $bin + '\' + $f.Name
  try {
    if ((Get-Sha256 $to) -eq $f.Sha256) { continue }
    [IO.File]::Copy($utf8.GetString([Convert]::FromBase64String($f.From)), $to, $true)
    $got = Get-Sha256 $to
  } catch { if (Test-Blocked $_.Exception) { Leave 14 } else { Leave 12 } }
  if (-not $got) { Leave 14 }
  if ($got -ne $f.Sha256) { try { [IO.File]::Delete($to) } catch { }; Leave 13 }
}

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
