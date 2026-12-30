# install.ps1 — install the native recs for Windows x64 from GitHub releases
#
# Usage (PowerShell):
#   irm https://raw.githubusercontent.com/benbernard/RecordStream/master/install.ps1 | iex
#
# Environment variables:
#   INSTALL_DIR — custom install directory (default: %LOCALAPPDATA%\Programs\recs)
#   VERSION     — specific release tag to install (default: latest)
#   RESTORE     — set to 1 to put back the recs.exe that an install replaced

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$repo = 'benbernard/RecordStream'
$asset = 'recs-native-windows-x64.tar.gz'
$dir = if ($env:INSTALL_DIR) { $env:INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA 'Programs\recs' }
$dir = [IO.Path]::GetFullPath($dir)
$current = Join-Path $dir 'recs.exe'
$previous = Join-Path $dir 'recs.previous.exe'
$marker = Join-Path $dir '.recs-native-current'

if ($env:RESTORE -eq '1') {
  if (-not (Test-Path $previous)) { throw "$previous does not exist." }
  Move-Item -Force $previous $current
  Remove-Item -Force -ErrorAction SilentlyContinue $marker
  Write-Output "Restored $current"
  return
}

# The native archives reach a release after its five builds finish, later
# than the TypeScript binaries. Use the newest release that has them.
$tag = $env:VERSION
if (-not $tag) {
  $tag = Invoke-RestMethod "https://api.github.com/repos/$repo/releases?per_page=20" |
    ForEach-Object { $_ } |
    Where-Object { $_.assets.name -contains 'recs-native-SHA256SUMS' } |
    Select-Object -First 1 -ExpandProperty tag_name
  if (-not $tag) { throw 'No recent release has native archives.' }
}
if ($tag -notmatch '^v[0-9]+\.[0-9]+\.[0-9]+$') { throw "Unexpected release tag '$tag'." }
$base = "https://github.com/$repo/releases/download/$tag"

$created = -not (Test-Path $dir)
New-Item -ItemType Directory -Force $dir | Out-Null
$stage = Join-Path $dir ('.recs-install-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory $stage | Out-Null
try {
  $archive = Join-Path $stage $asset
  $sums = Join-Path $stage 'recs-native-SHA256SUMS'
  Write-Output "Downloading $asset from $tag..."
  Invoke-WebRequest -UseBasicParsing "$base/$asset" -OutFile $archive
  Invoke-WebRequest -UseBasicParsing "$base/recs-native-SHA256SUMS" -OutFile $sums
  $expected = Get-Content $sums |
    Where-Object { ($_ -split '\s+')[1] -eq $asset } |
    ForEach-Object { ($_ -split '\s+')[0] } |
    Select-Object -First 1
  $actual = (Get-FileHash -Algorithm SHA256 $archive).Hash.ToLower()
  if (-not $expected -or $expected -ne $actual) { throw "Checksum mismatch for $asset." }

  # Windows 10 and later include tar.exe.
  & "$env:SystemRoot\System32\tar.exe" -xzf $archive -C $stage
  if ($LASTEXITCODE -ne 0) { throw 'Could not extract the archive.' }
  Remove-Item $archive, $sums
  & (Join-Path $stage 'recs.exe') --version
  if ($LASTEXITCODE -ne 0) { throw 'The downloaded recs.exe did not run.' }

  # Keep each binary beside its licenses in a versioned directory.
  $dest = Join-Path $dir ".recs-native-$tag-windows-x64"
  if (Test-Path $dest) { Remove-Item -Recurse -Force $dest }
  Move-Item $stage $dest
} finally {
  if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
}

# The first native install keeps the command it replaces.
if ((Test-Path $current) -and -not (Test-Path $marker)) {
  Move-Item -Force $current $previous
}
Copy-Item -Force (Join-Path $dest 'recs.exe') $current
Set-Content -Path $marker -Value $tag

# A session with administrator rights, such as SSH or an elevated terminal,
# creates files that belong to the Administrators group. Inside the user's
# profile, hand what this install wrote to the user it ran as. Elsewhere,
# such as Program Files, that ownership is what keeps the files protected.
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$userHome = [Environment]::GetFolderPath('UserProfile').TrimEnd('\') + '\'
if ($identity.Owner.Value -ne $identity.User.Value -and
    $dir.StartsWith($userHome, [StringComparison]::OrdinalIgnoreCase)) {
  try {
    # List the new directory without entering links, then name each entry.
    $own = New-Object 'Collections.Generic.List[string]'
    $own.Add($dest)
    for ($i = 0; $i -lt $own.Count; $i++) {
      if (-not [IO.Directory]::Exists($own[$i])) { continue }
      foreach ($entry in Get-ChildItem -Force -LiteralPath $own[$i]) {
        if (-not ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint)) { $own.Add($entry.FullName) }
      }
    }
    $own.Add($current)
    $own.Add($marker)
    if ($created) { $own.Add($dir) }
    foreach ($path in $own) {
      if ((Get-Item -Force -LiteralPath $path).Attributes -band [IO.FileAttributes]::ReparsePoint) { continue }
      & "$env:SystemRoot\System32\icacls.exe" $path /setowner ('*' + $identity.User.Value) /L /Q | Out-Null
      if ($LASTEXITCODE -ne 0) { Write-Warning "Could not make $($identity.Name) the owner of $path." }
    }
  } catch {
    Write-Warning "Could not make $($identity.Name) the owner of the installed files: $_"
  }
}

# Add the directory to the user's PATH, keeping the stored value unexpanded.
$key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
$stored = [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
$entries = $stored -split ';' | Where-Object { $_ }
if ($entries -notcontains $dir) {
  $kind = if ($stored) { $key.GetValueKind('Path') } else { [Microsoft.Win32.RegistryValueKind]::ExpandString }
  $key.SetValue('Path', ((@($entries) + $dir) -join ';'), $kind)
  # Setting and clearing a variable tells running programs to reload the environment.
  [Environment]::SetEnvironmentVariable('RECS_INSTALL_REFRESH', '1', 'User')
  [Environment]::SetEnvironmentVariable('RECS_INSTALL_REFRESH', $null, 'User')
  Write-Output "Added $dir to your user PATH. Open a new terminal to use recs."
}
$key.Close()

Write-Output "Installed native recs $tag in $dir"
if (Test-Path $previous) {
  Write-Output "To switch back:  Move-Item -Force '$previous' '$current'"
} else {
  Write-Output "To remove it:  Remove-Item '$current'"
}
