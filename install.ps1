# Bootstrap for Windows: download herdr-kit.exe for this machine from a GitHub release, check its sha256, put it in
# %LOCALAPPDATA%\herdr-kit\bin, then run `herdr-kit install` with the remaining arguments (try --dry-run first).
# PATH is changed only with -AddToPath, and then only the USER Path (never the machine Path).
#
#   powershell -ExecutionPolicy Bypass -File install.ps1 [-AddToPath] [herdr-kit install options]
#
# Settings: HERDR_KIT_VERSION (a tag like v0.6.0; default: the latest release), HERDR_KIT_REPO (default
# St0nefish/herdr-kit), HERDR_KIT_BIN_DIR, HERDR_KIT_BASE_URL (a mirror holding the release files; skips gh).
# Download: `gh release download` when gh is installed and logged in (works for a private repo), otherwise the public
# release URL (works once the repo or its releases are public).
# No param() block: a declared parameter set would make PowerShell try to bind `--dry-run` and the like as its own
# parameters. -AddToPath is picked out by hand; every other argument goes to `herdr-kit install` unchanged.
$AddToPath = $false
$InstallArgs = @()
foreach ($a in $args) {
  if ("$a" -ieq '-AddToPath') { $AddToPath = $true } else { $InstallArgs += "$a" }
}
$ErrorActionPreference = 'Stop'
$repo = if ($env:HERDR_KIT_REPO) { $env:HERDR_KIT_REPO } else { 'St0nefish/herdr-kit' }
$version = if ($env:HERDR_KIT_VERSION) { $env:HERDR_KIT_VERSION } else { 'latest' }
$binDir = if ($env:HERDR_KIT_BIN_DIR) { $env:HERDR_KIT_BIN_DIR } else { Join-Path $env:LOCALAPPDATA 'herdr-kit\bin' }

$cpu = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
$arch = switch ($cpu) {
  'AMD64' { 'x86_64' }
  'ARM64' { 'aarch64' }
  default { throw "herdr-kit: no release build for $cpu; build it with cargo (README.md)" }
}
$asset = "herdr-kit-$arch-pc-windows-msvc.zip"
$tmp = Join-Path ([IO.Path]::GetTempPath()) ('herdr-kit-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $tmp | Out-Null
try {
  $gh = Get-Command gh -ErrorAction SilentlyContinue
  $ghOk = $false
  if ($gh -and -not $env:HERDR_KIT_BASE_URL) { & gh auth status *> $null; $ghOk = ($LASTEXITCODE -eq 0) }
  if ($ghOk) {
    $tagArg = @()
    if ($version -ne 'latest') { $tagArg = @($version) }
    & gh release download @tagArg --repo $repo --pattern $asset --pattern "$asset.sha256" --dir $tmp
    if ($LASTEXITCODE -ne 0) { throw "herdr-kit: gh release download failed" }
  } else {
    $base = if ($env:HERDR_KIT_BASE_URL) { $env:HERDR_KIT_BASE_URL } elseif ($version -eq 'latest') { "https://github.com/$repo/releases/latest/download" } else { "https://github.com/$repo/releases/download/$version" }
    foreach ($f in @($asset, "$asset.sha256")) {
      Invoke-WebRequest -UseBasicParsing -Uri "$base/$f" -OutFile (Join-Path $tmp $f)
    }
  }
  $want = ((Get-Content -Raw (Join-Path $tmp "$asset.sha256")).Trim() -split '\s+')[0].ToLowerInvariant()
  $got = (Get-FileHash -Algorithm SHA256 -Path (Join-Path $tmp $asset)).Hash.ToLowerInvariant()
  if ($want -ne $got) { throw "herdr-kit: sha256 mismatch for $asset (expected $want, got $got); nothing installed" }
  Expand-Archive -Path (Join-Path $tmp $asset) -DestinationPath (Join-Path $tmp 'x') -Force
  New-Item -ItemType Directory -Force -Path $binDir | Out-Null
  $exe = Join-Path $binDir 'herdr-kit.exe'
  # A running herdr-kit.exe (the watcher) cannot be overwritten, but it can be renamed out of the way.
  if (Test-Path $exe) {
    $old = Join-Path $binDir 'herdr-kit.old.exe'
    Remove-Item -Force $old -ErrorAction SilentlyContinue
    Move-Item -Force $exe $old
  }
  Copy-Item -Force (Join-Path $tmp 'x\herdr-kit.exe') $exe
  Remove-Item -Force (Join-Path $binDir 'herdr-kit.old.exe') -ErrorAction SilentlyContinue
} finally {
  Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
Write-Output "herdr-kit: installed $(& $exe version) to $exe"

$userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
if ($null -eq $userPath) { $userPath = '' }
$inUser = ($userPath -split ';' | Where-Object { $_.TrimEnd('\') -ieq $binDir.TrimEnd('\') }).Count -gt 0
if (-not $inUser) {
  if ($AddToPath) {
    $new = if ($userPath) { $userPath.TrimEnd(';') + ';' + $binDir } else { $binDir }
    [Environment]::SetEnvironmentVariable('Path', $new, 'User')
    $env:Path = $env:Path.TrimEnd(';') + ';' + $binDir
    Write-Output "herdr-kit: added $binDir to your user PATH. Restart your terminals and agents so they see it."
  } else {
    Write-Output "herdr-kit: $binDir is not on your user PATH. The agents' hooks run herdr-kit from PATH: re-run with"
    Write-Output "  -AddToPath, or add it yourself (Settings > System > About > Advanced system settings > Environment"
    Write-Output "  Variables > User variables > Path), then restart your terminals and agents."
  }
}

& $exe install @InstallArgs
exit $LASTEXITCODE
