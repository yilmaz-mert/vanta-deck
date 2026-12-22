# Installs (or repairs, or updates) the Windows service VantaDeckHw.
#
# Runs elevated, once, behind one UAC prompt (installer.rs). The @...@ places
# are filled only with values Rust has parsed: base64, hex, a SID. A fresh
# installation that fails is undone; the exit code says where.
#
# PawnIO is shared with other programs: an installed one is left exactly as it
# is, and it is never removed. core/service_setup.ps1 stands before this.

$name = 'VantaDeckHw'
$bin = $app + '\hardware'
$data = $shared + '\hardware'
$settings = $data + '\config'
$exe = $bin + '\vanta-hw-service.exe'
$config = $settings + '\config.json'
$pawnio = $bin + '\PawnIO_setup.exe'
$pawnioKeys = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\PawnIO', 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\PawnIO'

$files = @(
@FILES@
)
$configBytes = [Convert]::FromBase64String('@CONFIG@')
# 'Manual', or 'Automatic' when the user wants it to start with Windows.
$mode = '@MODE@'
# The one user who may talk to the service besides administrators.
$user = '@USER@'
# That user may start, stop and query the service - not change or delete it.
$rights = '@SERVICE_SDDL@'

# What the service writes, the BIOS backup above all: everyone may read it, nobody else change it.
$dataAcl = $binAcl
# The installing user may add files and read, change and delete them, but not run them.
$settingsAcl = '@DATA_SDDL@'

$old = Get-Service -Name $name -ErrorAction SilentlyContinue

function Leave([int]$code) {
  try { [IO.File]::Delete($pawnio) } catch { }
  if ($code -ne 0 -and -not $old) {
    & $sc delete $name | Out-Null
    foreach ($f in $files) { try { [IO.File]::Delete($bin + '\' + $f.Name) } catch { } }
    # Behind a link lies someone else's folder: nothing in it is ours to delete.
    $ours = $settings, $data, $shared
    foreach ($d in $shared, $data) { try { if ([IO.Directory]::Exists($d) -and (Test-Link $d)) { $ours = @() } } catch { $ours = @() } }
    foreach ($d in $ours | Where-Object { $_ -ne $shared }) {
      try { if ([IO.Directory]::Exists($d) -and -not (Test-Link $d)) { foreach ($f in [IO.Directory]::GetFiles($d)) { [IO.File]::Delete($f) } } } catch { }
    }
    foreach ($d in @($bin, $app) + $ours) { try { [IO.Directory]::Delete($d, $false) } catch { } }
  }
  exit $code
}

function Test-PawnIo { return @($pawnioKeys | Where-Object { Test-Path -LiteralPath $_ }).Count -gt 0 }

# 1. A running service gives the fans back to the BIOS and lets go of its files first.
if ($old) { try { Stop-Old $old 'vanta-hw-service' } catch { Leave 18 } }

# 2. Program Files.
Copy-Programs

# 3. The PawnIO driver, only when there is none. Its installer was just checked
# above, in a folder only administrators may write to.
if (-not (Test-PawnIo)) {
  if (-not [IO.File]::Exists($pawnio)) { Leave 19 }
  try { $setup = Start-Process -FilePath $pawnio -ArgumentList '-install', '-silent' -WorkingDirectory $bin -WindowStyle Hidden -Wait -PassThru } catch { Leave 19 }
  # 3010: installed, complete after a restart.
  if ((0, 3010) -notcontains $setup.ExitCode -or -not (Test-PawnIo)) { Leave 19 }
}
try { [IO.File]::Delete($pawnio) } catch { }

# 4. ProgramData: the settings folder is closed while the first config goes in,
# then opened to the user. The anchor keeps it from ever being empty: an empty
# one could be turned into a link by the user who may write to it.
try {
  Set-Folder $shared $sharedAcl
  Set-Folder $data $dataAcl
  # A first installation has nothing to keep: a file that was here before may be
  # anyone's, and the service would take a planted backup for the BIOS's values.
  if (-not $old) { foreach ($f in [IO.Directory]::GetFiles($data)) { [IO.File]::Delete($f) } }
  Set-Folder $settings $closedAcl
  [IO.File]::Delete($config)
  [IO.File]::WriteAllBytes($config, $configBytes)
  $anchor = $settings + '\.vanta-deck'
  [IO.File]::Delete($anchor)
  [IO.File]::WriteAllBytes($anchor, [byte[]]@(0))
  $acl = New-Object Security.AccessControl.FileSecurity
  $acl.SetSecurityDescriptorSddlForm($anchorAcl)
  [IO.File]::SetAccessControl($anchor, $acl)
  Set-Folder $settings $settingsAcl
} catch { Leave 15 }

# 5. The service. Every path is quoted; nothing in the line comes from outside.
$q = [string][char]34
$line = $q + $exe + $q + ' --service --config ' + $q + $config + $q + ' --data ' + $q + $data + $q + ' --user ' + $user
$about = 'Vanta Deck hardware sensors and fan control. Runs while started from Vanta Deck (or with Windows, if chosen there); stopping it gives the fans back to the BIOS.'
try {
  if ($old) {
    $change = @{ PathName = $line; StartMode = $mode; ServiceType = [byte]16; ErrorControl = [byte]1; StartName = 'LocalSystem'; DisplayName = 'Vanta Deck Hardware' }
    $result = Get-CimInstance -ClassName Win32_Service -Filter "Name='VantaDeckHw'" | Invoke-CimMethod -MethodName Change -Arguments $change
    if ($result.ReturnValue -ne 0) { Leave 16 }
    try { Set-Service -Name $name -Description $about } catch { }
  } else {
    [void](New-Service -Name $name -BinaryPathName $line -DisplayName 'Vanta Deck Hardware' -Description $about -StartupType $mode)
  }
  if ((Get-ItemProperty -LiteralPath ('HKLM:\SYSTEM\CurrentControlSet\Services\' + $name)).ImagePath -ne $line) { Leave 16 }
} catch { Leave 16 }
& $sc sdset $name $rights | Out-Null
if ($LASTEXITCODE -ne 0) { Leave 17 }
# A service that was killed comes back, and its first act is to give the fans
# it left behind back to the BIOS.
& $sc failure $name 'reset=' 3600 'actions=' 'restart/1000/restart/10000/restart/60000' | Out-Null
if ($LASTEXITCODE -ne 0) { Leave 20 }
exit 0
