# Run the real install.ps1 against a local archive and check who owns the result.
#
# A session with administrator rights (SSH, an elevated terminal, a CI runner)
# creates files that belong to the Administrators group. The installer must
# leave them with the user it ran as.
#
# Usage: pwsh native/tests/install_windows.ps1 recs-windows-x64.tar.gz

param([Parameter(Mandatory)][string]$Archive)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$work = Join-Path ([IO.Path]::GetTempPath()) ('recs-install-test-' + [guid]::NewGuid().ToString('N'))
$served = Join-Path $work 'served'
New-Item -ItemType Directory $served | Out-Null
$asset = 'recs-native-windows-x64.tar.gz'
Copy-Item $Archive (Join-Path $served $asset)
$hash = (Get-FileHash -Algorithm SHA256 (Join-Path $served $asset)).Hash.ToLower()
Set-Content (Join-Path $served 'recs-native-SHA256SUMS') "$hash  $asset"

# A function is found before a cmdlet, so the installer downloads from $served.
function Invoke-WebRequest {
  param([switch]$UseBasicParsing, [Parameter(Position = 0)][string]$Uri, [string]$OutFile)
  Copy-Item (Join-Path $served (Split-Path -Leaf $Uri)) $OutFile
}

# The installer adds its directory to the user's PATH. Put the stored value back.
$key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
$had = $key.GetValueNames() -contains 'Path'
$stored = $key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
$kind = if ($had) { $key.GetValueKind('Path') }
$env:INSTALL_DIR = Join-Path $work 'prefix'
$env:VERSION = 'v9.9.9'
try {
  & (Join-Path $root 'install.ps1')
} finally {
  if ($had) { $key.SetValue('Path', $stored, $kind) } else { $key.DeleteValue('Path', $false) }
  $key.Close()
}

$me = [Security.Principal.WindowsIdentity]::GetCurrent()
Write-Output "New files default to owner $($me.Owner.Value); the user is $($me.User.Value)"
$installed = @(Get-Item -Force $env:INSTALL_DIR) + @(Get-ChildItem -Recurse -Force $env:INSTALL_DIR)
$wrong = @($installed | Where-Object {
    (Get-Acl -LiteralPath $_.FullName).GetOwner([Security.Principal.SecurityIdentifier]).Value -ne $me.User.Value
  })
$ran = & (Join-Path $env:INSTALL_DIR 'recs.exe') --version
Remove-Item -Recurse -Force $work
if (-not $ran) { throw 'The installed recs.exe did not run.' }
if ($wrong) { throw ("Not owned by the installing user:`n" + (($wrong | ForEach-Object FullName) -join "`n")) }
Write-Output "All $($installed.Count) installed entries belong to the installing user"
