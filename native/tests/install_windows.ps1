# Run the real install.ps1 against a local archive and check who owns the result.
#
# A session with administrator rights (SSH, an elevated terminal, a CI runner)
# creates files that belong to the Administrators group. Inside the user's
# profile the installer must leave its own files with the user it ran as, and
# leave everything else as it found it.
#
# Usage: pwsh native/tests/install_windows.ps1 recs-windows-x64.tar.gz

param([Parameter(Mandatory)][string]$Archive)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$me = [Security.Principal.WindowsIdentity]::GetCurrent()
$elevated = $me.Owner.Value -ne $me.User.Value
Write-Output "New files default to owner $($me.Owner.Value); the user is $($me.User.Value)"
if (-not $elevated -and $env:CI -eq 'true') { throw 'This runner no longer creates files as Administrators, so nothing here is tested.' }

function Get-Owner([string]$Path) {
  (Get-Acl -LiteralPath $Path).GetOwner([Security.Principal.SecurityIdentifier]).Value
}
function Get-Tree([string]$Path) {
  @(Get-Item -Force -LiteralPath $Path) + @(Get-ChildItem -Recurse -Force -LiteralPath $Path) | ForEach-Object FullName
}
# A function is found before a cmdlet, so the installer downloads from $served.
function Invoke-WebRequest {
  param([switch]$UseBasicParsing, [Parameter(Position = 0)][string]$Uri, [string]$OutFile)
  Copy-Item (Join-Path $served (Split-Path -Leaf $Uri)) $OutFile
}

$work = Join-Path ([IO.Path]::GetTempPath()) ('recs install test ' + [guid]::NewGuid().ToString('N'))
$outside = if ($env:RUNNER_TEMP) { Join-Path $env:RUNNER_TEMP ('recs install test ' + [guid]::NewGuid().ToString('N')) }
$served = Join-Path $work 'served'
$asset = 'recs-native-windows-x64.tar.gz'
$failures = @()
# The installer reads these and adds its directory to the user's PATH. Put all of it back.
$before = @{ INSTALL_DIR = $env:INSTALL_DIR; VERSION = $env:VERSION; RESTORE = $env:RESTORE }
$key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
$had = $key.GetValueNames() -contains 'Path'
$stored = $key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
$kind = if ($had) { $key.GetValueKind('Path') }
try {
  New-Item -ItemType Directory $served | Out-Null
  Copy-Item $Archive (Join-Path $served $asset)
  $hash = (Get-FileHash -Algorithm SHA256 (Join-Path $served $asset)).Hash.ToLower()
  Set-Content (Join-Path $served 'recs-native-SHA256SUMS') "$hash  $asset"
  $env:VERSION = 'v9.9.9'
  $env:RESTORE = $null

  # A directory the installer creates is the user's, with everything in it.
  $env:INSTALL_DIR = Join-Path $work 'fresh prefix'
  & (Join-Path $root 'install.ps1')
  if (-not (& (Join-Path $env:INSTALL_DIR 'recs.exe') --version)) { $failures += 'The installed recs.exe did not run.' }
  $failures += @(Get-Tree $env:INSTALL_DIR | Where-Object { (Get-Owner $_) -ne $me.User.Value } |
      ForEach-Object { "Not the installing user's: $_" })

  # In a directory that was already there, a second install of the same
  # release still owns its files, and another program's recs.exe is left alone.
  $env:INSTALL_DIR = Join-Path $work 'shared prefix'
  $other = Join-Path $env:INSTALL_DIR 'other\recs.exe'
  New-Item -ItemType Directory (Split-Path -Parent $other) | Out-Null
  Set-Content $other 'not ours'
  $kept = @{}
  foreach ($path in $env:INSTALL_DIR, $other) { $kept[$path] = Get-Owner $path }
  & (Join-Path $root 'install.ps1')
  & (Join-Path $root 'install.ps1')
  $ours = @(Get-Tree (Join-Path $env:INSTALL_DIR '.recs-native-v9.9.9-windows-x64')) +
    (Join-Path $env:INSTALL_DIR 'recs.exe') + (Join-Path $env:INSTALL_DIR '.recs-native-current')
  $failures += @($ours | Where-Object { (Get-Owner $_) -ne $me.User.Value } | ForEach-Object { "Not the installing user's: $_" })
  $failures += @($kept.Keys | Where-Object { (Get-Owner $_) -ne $kept[$_] } | ForEach-Object { "Owner changed: $_" })

  # Outside the profile, Administrators owning the files is what protects them.
  if ($outside) {
    $env:INSTALL_DIR = $outside
    & (Join-Path $root 'install.ps1')
    $failures += @(Get-Tree $outside | Where-Object { (Get-Owner $_) -ne $me.Owner.Value } |
        ForEach-Object { "Handed to the user outside the profile: $_" })
  }
} finally {
  foreach ($name in $before.Keys) { [Environment]::SetEnvironmentVariable($name, $before[$name]) }
  if ($had) { $key.SetValue('Path', $stored, $kind) } else { $key.DeleteValue('Path', $false) }
  $key.Close()
  # Setting and clearing a variable tells running programs to reload the environment.
  [Environment]::SetEnvironmentVariable('RECS_INSTALL_REFRESH', '1', 'User')
  [Environment]::SetEnvironmentVariable('RECS_INSTALL_REFRESH', $null, 'User')
  foreach ($path in $work, $outside) { if ($path -and (Test-Path -LiteralPath $path)) { Remove-Item -Recurse -Force -LiteralPath $path } }
}
if ($failures) { throw ($failures -join "`n") }
Write-Output $(if ($elevated) { 'Every installed entry has the right owner' } else { 'Installed; ownership needs a session with administrator rights to test' })
