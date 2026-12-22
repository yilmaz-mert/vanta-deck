# What the elevated scripts of both services share (each module's installer.rs
# puts it in front of its own). Fixed text; it only sets and defines.
$ErrorActionPreference = 'Stop'
# A user's own modules and programs must not be found here.
$env:PSModulePath = $PSHOME + '\Modules'
$env:Path = [Environment]::SystemDirectory

$sc = [Environment]::SystemDirectory + '\sc.exe'
$app = [Environment]::GetFolderPath('ProgramFiles') + '\Vanta Deck'
$shared = [Environment]::GetFolderPath('CommonApplicationData') + '\Vanta Deck'

# SYSTEM and administrators only; everyone may read and run what is in Program Files.
$binAcl = 'O:BAG:SYD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)'
$sharedAcl = 'O:BAG:SYD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;;0x1200a9;;;BU)'
$closedAcl = 'O:BAG:SYD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)'
$anchorAcl = 'O:BAG:SYD:P(A;;FA;;;SY)(A;;FA;;;BA)'

function Test-Link([string]$path) { return [bool]([IO.File]::GetAttributes($path) -band [IO.FileAttributes]::ReparsePoint) }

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
  if ([IO.Directory]::Exists($path) -and (Test-Link $path)) { throw 'a link' }
  if (-not $sddl) { [void][IO.Directory]::CreateDirectory($path); return }
  $acl = New-Object Security.AccessControl.DirectorySecurity
  $acl.SetSecurityDescriptorSddlForm($sddl)
  if ([IO.Directory]::Exists($path)) { [IO.Directory]::SetAccessControl($path, $acl) } else { [void][IO.Directory]::CreateDirectory($path, $acl) }
}

# Throws when the service does not stop; then waits for its process to be gone.
function Stop-Old($old, [string]$process) {
  if ($old.Status -ne 'Stopped') {
    if ($old.Status -ne 'StopPending') { $old.Stop() }
    $old.WaitForStatus('Stopped', [TimeSpan]::FromSeconds(20))
  }
  for ($i = 0; $i -lt 50 -and (Get-Process -Name $process -ErrorAction SilentlyContinue); $i++) { Start-Sleep -Milliseconds 100 }
}

# Program Files: copied, then checked where no one else can change them. For an
# installation, which has $bin, $files and its own Leave.
function Copy-Programs {
  try { Set-Folder $app ''; Set-Folder $bin $binAcl } catch { Leave 11 }
  foreach ($f in $files) {
    $to = $bin + '\' + $f.Name
    try {
      if ((Get-Sha256 $to) -eq $f.Sha256) { continue }
      [IO.File]::Copy([Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($f.From)), $to, $true)
      $got = Get-Sha256 $to
    } catch { if (Test-Blocked $_.Exception) { Leave 14 } else { Leave 12 } }
    if (-not $got) { Leave 14 }
    if ($got -ne $f.Sha256) { try { [IO.File]::Delete($to) } catch { }; Leave 13 }
  }
}

