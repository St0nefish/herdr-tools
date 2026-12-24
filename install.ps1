# herdr-tools installer for Windows (PowerShell 5.1 and 7): downloads hrdr.exe for this machine from a GitHub
# release, checks it against the release's SHA256SUMS, puts it in %LOCALAPPDATA%\herdr-tools\bin, then sets up the
# plugins and mods with `hrdr install` (it shows its plan and asks first). Re-run it to upgrade.
#
#   irm https://raw.githubusercontent.com/St0nefish/herdr-tools/master/install.ps1 | iex
#   & ([scriptblock]::Create((irm https://raw.githubusercontent.com/St0nefish/herdr-tools/master/install.ps1))) -Yes -AddToPath
#   powershell -ExecutionPolicy Bypass -File install.ps1 [options]
#
# A private fork or mirror (HERDR_TOOLS_REPO): fetch the script with gh (log in to gh, or set GH_TOKEN):
#   & ([scriptblock]::Create((gh api repos/<owner>/<repo>/contents/install.ps1 -H 'Accept: application/vnd.github.raw' | Out-String)))
#
# `irm | iex` cannot pass arguments: use the environment variables, or the scriptblock form above.
#   -Version <vX.Y.Z>      HERDR_TOOLS_VERSION        a release (default: the latest)
#   -InstallDir <dir>      HERDR_TOOLS_INSTALL_DIR    where hrdr.exe goes (default %LOCALAPPDATA%\herdr-tools\bin)
#   -NoInstall             HERDR_TOOLS_NO_INSTALL=1   the binary only; do not run `hrdr install`
#   -Components <a,b>      HERDR_TOOLS_COMPONENTS     passed to `hrdr install --only`
#   -Yes                   HERDR_TOOLS_YES=1          install the components without asking
#   -AddToPath             HERDR_TOOLS_ADD_TO_PATH=1  add the folder to your USER Path (never the machine Path)
#   anything else          passed to `hrdr install` (e.g. --dry-run, --force, --source <path>)
# The Path is changed only with -AddToPath. Without -Yes and without an interactive console, it shows the plan and
# prints the command to run.
#
# Downloads, first that applies: HERDR_TOOLS_BASE_URL (a mirror: <base>/latest holds the tag, <base>/download/<tag>/
# the files); gh, when it is logged in (also reads a private repo); GH_TOKEN or GITHUB_TOKEN (the REST API);
# anonymous HTTPS (a public repo). HERDR_TOOLS_REPO names another owner/repo.
#
# No param() block: PowerShell would try to bind `--dry-run` and the like as its own parameters. Everything runs in
# a child scope (nothing leaks into the session `iex` runs in) and never calls `exit` there, which would close the
# window: a failure is reported and $LASTEXITCODE set; run with -File, the exit code is the result.
& {
  $ErrorActionPreference = 'Stop'
  $ProgressPreference = 'SilentlyContinue'
  $PSNativeCommandUseErrorActionPreference = $false # 7.3+: a native exit code is not an error here
  $code = 0
  $tmp = $null

  function Say([string]$m) { Write-Host "herdr-tools: $m" }
  function Fail([string]$m) { throw "herdr-tools: $m" }

  # A native program under $ErrorActionPreference = 'Stop': on 5.1 any stderr line would become a terminating
  # error. Returns its exit code and stdout lines; never throws.
  function Invoke-Native([string]$file, [string[]]$argv) {
    $eap = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
      $out = & $file @argv 2>$null
      $rc = $LASTEXITCODE
    } catch {
      $out = @()
      $rc = -1
    } finally {
      $ErrorActionPreference = $eap
    }
    [pscustomobject]@{ Code = $rc; Out = @($out) }
  }

  # GET $url into $file; the HTTP status (200 on success). Redirects are followed by hand so the token is sent
  # only to the host it was meant for (GitHub's asset downloads redirect to a storage host that rejects it).
  function Get-Url([string]$url, [string]$file, [bool]$auth, [string]$accept) {
    if ($url -like 'file:*') {
      $p = ([Uri]$url).LocalPath
      if (-not (Test-Path -LiteralPath $p -PathType Leaf)) { return 404 }
      Copy-Item -LiteralPath $p -Destination $file -Force
      return 200
    }
    $handler = New-Object System.Net.Http.HttpClientHandler
    $handler.AllowAutoRedirect = $false
    $client = New-Object System.Net.Http.HttpClient($handler)
    $client.Timeout = [TimeSpan]::FromMinutes(5)
    try {
      $u = [Uri]$url
      $sendAuth = $auth
      for ($i = 0; $i -lt 8; $i++) {
        $req = New-Object System.Net.Http.HttpRequestMessage([System.Net.Http.HttpMethod]::Get, $u)
        [void]$req.Headers.TryAddWithoutValidation('User-Agent', 'herdr-tools-install')
        if ($accept) { [void]$req.Headers.TryAddWithoutValidation('Accept', $accept) }
        if ($sendAuth) { [void]$req.Headers.TryAddWithoutValidation('Authorization', "Bearer $token") }
        $resp = $client.SendAsync($req).GetAwaiter().GetResult()
        $status = [int]$resp.StatusCode
        if ($status -ge 300 -and $status -lt 400 -and $null -ne $resp.Headers.Location) {
          $next = $resp.Headers.Location
          if (-not $next.IsAbsoluteUri) { $next = New-Object Uri($u, $next) }
          $resp.Dispose()
          if ($u.Scheme -eq 'https' -and $next.Scheme -ne 'https') { Fail "refusing a redirect from https to $($next.Scheme)" }
          if ($next.Host -ne $u.Host) { $sendAuth = $false }
          $u = $next
          continue
        }
        if ($status -ne 200) {
          $resp.Dispose()
          return $status
        }
        $fs = [IO.File]::Create($file)
        try { $resp.Content.CopyToAsync($fs).GetAwaiter().GetResult() } finally { $fs.Dispose(); $resp.Dispose() }
        return 200
      }
      Fail "too many redirects for $url"
    } finally {
      $client.Dispose()
    }
  }

  function Show-PrivateHint([string]$repo, [int]$status) {
    $m = @(
      "herdr-tools: GitHub has no release of $repo for an anonymous download (HTTP $status).",
      "  Either $repo has no release yet, or it is private (a fork or mirror), and then downloads need a GitHub login:",
      "    gh auth login                then re-run (gh is used when it is logged in), or",
      "    `$env:GH_TOKEN = '<a token that can read $repo>'   then re-run.",
      "  To fetch this script itself from a private repo:",
      "    & ([scriptblock]::Create((gh api repos/$repo/contents/install.ps1 -H 'Accept: application/vnd.github.raw' | Out-String)))",
      "  A public repo with a release needs neither."
    )
    throw ($m -join [Environment]::NewLine)
  }

  function Test-Flag([string]$v) { return ($v -eq '1' -or $v -ieq 'true' -or $v -ieq 'yes') }

  try {
    # TLS 1.2 for Windows PowerShell 5.1 (.NET Framework may default to older protocols); added, never removed.
    try {
      [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    } catch { }
    Add-Type -AssemblyName System.Net.Http

    $repo = if ($env:HERDR_TOOLS_REPO) { $env:HERDR_TOOLS_REPO } else { 'St0nefish/herdr-tools' }
    $want = "$env:HERDR_TOOLS_VERSION"
    $dir = if ($env:HERDR_TOOLS_INSTALL_DIR) { $env:HERDR_TOOLS_INSTALL_DIR } elseif ($env:HERDR_TOOLS_BIN_DIR) { $env:HERDR_TOOLS_BIN_DIR } else { Join-Path $env:LOCALAPPDATA 'herdr-tools\bin' }
    $noInstall = Test-Flag $env:HERDR_TOOLS_NO_INSTALL
    $components = "$env:HERDR_TOOLS_COMPONENTS"
    $yes = Test-Flag $env:HERDR_TOOLS_YES
    $addToPath = Test-Flag $env:HERDR_TOOLS_ADD_TO_PATH
    $api = if ($env:HERDR_TOOLS_API_URL) { $env:HERDR_TOOLS_API_URL.TrimEnd('/') } else { 'https://api.github.com' }
    $web = if ($env:HERDR_TOOLS_GITHUB_URL) { $env:HERDR_TOOLS_GITHUB_URL.TrimEnd('/') } else { 'https://github.com' }

    # Our options are taken out (either -Name or --name); everything else goes to `hrdr install`, in order.
    $pass = New-Object System.Collections.Generic.List[string]
    # The caller's arguments arrive as one array (see the last lines), never re-parsed as parameters.
    $argv = @($args[0] | Where-Object { $null -ne $_ } | ForEach-Object { "$_" })
    for ($i = 0; $i -lt $argv.Count; $i++) {
      $a = $argv[$i]
      $name = ($a -replace '^-{1,2}', '').ToLowerInvariant()
      if ($a -notlike '-*') { $name = '' }
      # --name=value / -Name=value
      if ($a -match '^--?(version|installdir|install-dir|components)=(.*)$') {
        switch ($Matches[1].ToLowerInvariant()) {
          'version' { $want = $Matches[2] }
          'components' { $components = $Matches[2] }
          default { $dir = $Matches[2] }
        }
        continue
      }
      switch ($name) {
        { $_ -in 'version', 'installdir', 'install-dir', 'components' } {
          if ($i + 1 -ge $argv.Count) { Fail "$a needs a value" }
          $i++
          switch ($name) {
            'version' { $want = $argv[$i] }
            'components' { $components = $argv[$i] }
            default { $dir = $argv[$i] }
          }
          continue
        }
        { $_ -in 'noinstall', 'no-install' } { $noInstall = $true; continue }
        { $_ -in 'yes', 'y' } { $yes = $true; continue }
        { $_ -in 'addtopath', 'add-to-path' } { $addToPath = $true; continue }
        { $_ -in 'help', 'h', '?' } {
          Write-Host 'usage: install.ps1 [-Version vX.Y.Z] [-InstallDir <dir>] [-NoInstall] [-Components a,b] [-Yes] [-AddToPath] [hrdr install options]'
          Write-Host '       (irm | iex: set HERDR_TOOLS_VERSION, HERDR_TOOLS_INSTALL_DIR, HERDR_TOOLS_NO_INSTALL=1, HERDR_TOOLS_COMPONENTS, HERDR_TOOLS_YES=1, HERDR_TOOLS_ADD_TO_PATH=1)'
          $global:LASTEXITCODE = 0
          return
        }
        default { $pass.Add($a) }
      }
    }
    if ($repo -notmatch '^[A-Za-z0-9._-]+/[A-Za-z0-9._-]+$') { Fail "HERDR_TOOLS_REPO=$repo is not owner/repo" }
    if ($want) {
      $want = 'v' + $want.TrimStart('v')
      if ($want -notmatch '^v\d+\.\d+\.\d+$') { Fail "-Version $want is not vX.Y.Z" }
    }
    if (-not [IO.Path]::IsPathRooted($dir)) { Fail "the install folder must be an absolute path (got '$dir')" }
    $dir = [IO.Path]::GetFullPath($dir)
    if ($dir.Length -gt 3) { $dir = $dir.TrimEnd('\') }

    $cpu = $null
    try { $cpu = [string][System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture } catch { }
    if (-not $cpu) { $cpu = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE } }
    $arch = switch -regex ($cpu) {
      '^(X64|AMD64)$' { 'x86_64'; break }
      '^(Arm64|ARM64)$' { 'aarch64'; break }
      default { Fail "no release build for $cpu; build it with cargo: cargo install --git https://github.com/$repo" }
    }
    $target = "$arch-pc-windows-msvc"

    $token = if ($env:GH_TOKEN) { $env:GH_TOKEN } else { "$env:GITHUB_TOKEN" }
    $gh = Get-Command gh -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($env:HERDR_TOOLS_BASE_URL) {
      $via = 'base'
      $base = $env:HERDR_TOOLS_BASE_URL.TrimEnd('/')
    } elseif ($gh -and (Invoke-Native $gh.Source @('auth', 'status')).Code -eq 0) {
      $via = 'gh'
    } elseif ($token) {
      $via = 'token'
    } else {
      $via = 'anon'
    }

    $tmp = Join-Path ([IO.Path]::GetTempPath()) ('herdr-tools-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $tmp | Out-Null

    # The release: its tag and (REST API) its assets.
    $assets = @()
    switch ($via) {
      'base' {
        if ($want) { $tag = $want } else {
          $st = Get-Url "$base/latest" (Join-Path $tmp 'latest') $false $null
          if ($st -ne 200) { Fail "could not read $base/latest (HTTP $st)" }
          $tag = (Get-Content -Raw -LiteralPath (Join-Path $tmp 'latest')).Trim()
        }
      }
      'gh' {
        $a = @('release', 'view')
        if ($want) { $a += $want }
        $r = Invoke-Native $gh.Source ($a + @('--repo', $repo, '--json', 'tagName', '--jq', '.tagName'))
        if ($r.Code -ne 0) { Fail "gh could not find $(if ($want) { $want } else { 'a release' }) of $repo (is your gh login allowed to read it?)" }
        $tag = ($r.Out -join '').Trim()
      }
      default {
        $url = if ($want) { "$api/repos/$repo/releases/tags/$want" } else { "$api/repos/$repo/releases/latest" }
        $json = Join-Path $tmp 'release.json'
        $st = Get-Url $url $json ($via -eq 'token') 'application/vnd.github+json'
        if ($st -eq 404 -and $via -eq 'anon') { Show-PrivateHint $repo $st }
        if ($st -eq 404) { Fail "release $(if ($want) { $want } else { 'latest' }) of $repo not found, or the token cannot read $repo (HTTP 404)" }
        if ($st -eq 401 -or $st -eq 403) { Fail "GitHub refused the request (HTTP $st): a bad or expired token, or the API rate limit; try gh auth login" }
        if ($st -ne 200) { Fail "could not reach $url (HTTP $st)" }
        $rel = Get-Content -Raw -LiteralPath $json | ConvertFrom-Json
        $tag = [string]$rel.tag_name
        $assets = @($rel.assets)
      }
    }
    if ($tag -notmatch '^v\d+\.\d+\.\d+$') { Fail "the release tag '$tag' is not vX.Y.Z" }
    $version = $tag.Substring(1)
    $asset = "herdr-tools-$version-$target.zip"
    Say "installing herdr-tools $version ($target) into $dir"

    # One file of the release into $tmp; $true when it arrived.
    $get = {
      param([string]$n)
      $dest = Join-Path $tmp $n
      switch ($via) {
        'base' { $ok = (Get-Url "$base/download/$tag/$n" $dest $false $null) -eq 200 }
        'gh' { $ok = (Invoke-Native $gh.Source @('release', 'download', $tag, '--repo', $repo, '--pattern', $n, '--dir', $tmp, '--clobber')).Code -eq 0 }
        'token' {
          $x = $assets | Where-Object { $_.name -eq $n } | Select-Object -First 1
          $ok = $null -ne $x -and (Get-Url ([string]$x.url) $dest $true 'application/octet-stream') -eq 200
        }
        default { $ok = (Get-Url "$web/$repo/releases/download/$tag/$n" $dest $false $null) -eq 200 }
      }
      return ($ok -and (Test-Path -LiteralPath $dest -PathType Leaf))
    }
    if (-not (& $get 'SHA256SUMS')) { Fail "release $tag has no SHA256SUMS yet (published moments ago? retry in a few minutes)" }
    if (-not (& $get $asset)) { Fail "release $tag has no $asset (no build for this machine, or still being published; retry in a few minutes)" }
    $wanted = $null
    foreach ($line in (Get-Content -LiteralPath (Join-Path $tmp 'SHA256SUMS'))) {
      $f = $line.Trim() -split '\s+'
      if ($f.Count -ge 2 -and $f[1].TrimStart('*') -eq $asset) { $wanted = $f[0].ToLowerInvariant(); break }
    }
    if (-not $wanted) { Fail "SHA256SUMS of $tag does not list $asset" }
    $got = (Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $tmp $asset)).Hash.ToLowerInvariant()
    if ($got -ne $wanted) { Fail "sha256 mismatch for $asset (expected $wanted, got $got); nothing installed" }

    $x = Join-Path $tmp 'x'
    Expand-Archive -LiteralPath (Join-Path $tmp $asset) -DestinationPath $x -Force
    # The program is hrdr; releases up to v0.6.4 have it as herdr-tools (later archives hold both, see package.sh).
    $prog = 'hrdr'
    if (-not (Test-Path -LiteralPath (Join-Path $x 'hrdr.exe') -PathType Leaf)) { $prog = 'herdr-tools' }
    $newExe = Join-Path $x "$prog.exe"
    if (-not (Test-Path -LiteralPath $newExe -PathType Leaf)) { Fail "$asset holds no hrdr.exe" }
    $says = ((Invoke-Native $newExe @('version')).Out -join '').Trim()
    if ($says -ne "$prog $version") { Fail "the downloaded $prog.exe does not run here or is not $version (it said '$says'); nothing installed" }

    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    $exe = Join-Path $dir "$prog.exe"
    $before = ''
    if (Test-Path -LiteralPath $exe -PathType Leaf) { $before = ((Invoke-Native $exe @('version')).Out -join '').Trim() }
    # An install from before the rename: an upgrade too. Its file stays, sessions that run now still call it.
    $oldName = $null
    if ($prog -eq 'hrdr') {
      $oldName = Join-Path $dir 'herdr-tools.exe'
      if (-not (Test-Path -LiteralPath $oldName -PathType Leaf)) {
        $c = Get-Command herdr-tools -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
        $oldName = if ($c) { $c.Source } else { $null }
      }
      if (-not $before -and $oldName) { $before = ((Invoke-Native $oldName @('version')).Out -join '').Trim() }
    } elseif (Test-Path -LiteralPath (Join-Path $dir 'hrdr.exe') -PathType Leaf) {
      Say "warning: $version is from before herdr-tools became hrdr: it is installed as $exe, and hrdr.exe beside it stays"
    } else {
      # The plugins come from master, and their hooks run hrdr: without that name they would all do nothing.
      $also = Join-Path $dir 'hrdr.exe'
      Copy-Item -LiteralPath $newExe -Destination $also
      Say "$version is from before herdr-tools became hrdr: also installed as $also, the name the plugins' hooks run"
    }
    # Leftovers of earlier updates; one that is still running stays (and its name is skipped below).
    foreach ($f in 'hrdr.old*.exe', 'herdr-tools.old*.exe') {
      Get-ChildItem -LiteralPath $dir -Filter $f -ErrorAction SilentlyContinue | ForEach-Object {
        try { Remove-Item -LiteralPath $_.FullName -Force -ErrorAction Stop } catch { }
      }
    }
    $staged = Join-Path $dir "$prog.new.exe"
    Copy-Item -LiteralPath $newExe -Destination $staged -Force
    $old = $null
    if (Test-Path -LiteralPath $exe) {
      # A running .exe (the watcher) cannot be overwritten, but it can be renamed out of the way.
      foreach ($n in 0..9) {
        $p = Join-Path $dir $(if ($n -eq 0) { "$prog.old.exe" } else { "$prog.old-$n.exe" })
        if (-not (Test-Path -LiteralPath $p)) { $old = $p; break }
      }
      if (-not $old) { Fail "ten older copies of $prog.exe in $dir are still running; stop them and retry" }
      Move-Item -LiteralPath $exe -Destination $old -Force
    }
    try {
      Move-Item -LiteralPath $staged -Destination $exe -Force
    } catch {
      if ($old) { Move-Item -LiteralPath $old -Destination $exe -Force }
      throw
    }
    if ($old) { try { Remove-Item -LiteralPath $old -Force -ErrorAction Stop } catch { } }
    if (-not $before) { Say "installed $prog $version at $exe" }
    elseif ($before -eq "$prog $version") { Say "$prog $version was already at $exe (reinstalled)" }
    else { Say "updated $($before -replace '^\S+ ', '') -> $version at $exe" }
    if ($oldName) { Say "herdr-tools is now called hrdr. $oldName stays for sessions that still run it: restart your agents, then delete it" }

    # PATH: the user Path only, and only when asked. Read raw so %VARIABLES% in it survive the rewrite.
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
    try {
    $raw = [string]$key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
    $norm = { param($p) [Environment]::ExpandEnvironmentVariables($p).TrimEnd('\') }
    $inUser = @($raw -split ';' | Where-Object { $_ -and ((& $norm $_) -ieq $dir.TrimEnd('\')) }).Count -gt 0
    if (-not $inUser) {
      if ($addToPath) {
        $new = if ($raw) { $raw.TrimEnd(';') + ';' + $dir } else { $dir }
        $key.SetValue('Path', $new, [Microsoft.Win32.RegistryValueKind]::ExpandString)
        # Tell running programs (Explorer, new terminals) that the environment changed.
        [Environment]::SetEnvironmentVariable('HERDR_TOOLS_PATH_CHANGED', '1', 'User')
        [Environment]::SetEnvironmentVariable('HERDR_TOOLS_PATH_CHANGED', $null, 'User')
        $env:Path = $env:Path.TrimEnd(';') + ';' + $dir
        Say "added $dir to your user Path. Open a new terminal (and restart your agents) to pick it up."
      } else {
        Say "$dir is not on your user Path. The agents' hooks run $prog from Path: re-run with -AddToPath"
        Say "(or HERDR_TOOLS_ADD_TO_PATH=1), or add it in Settings > System > About > Advanced system settings >"
        Say "Environment Variables > User variables > Path; then restart your terminals and agents."
      }
    }
    } finally {
      $key.Close()
    }
    $first = Get-Command $prog -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($first -and ($first.Source -ine $exe)) { Say "warning: Path finds $($first.Source) before $exe; remove it or put $dir first" }

    Remove-Item -Recurse -Force -LiteralPath $tmp -ErrorAction SilentlyContinue
    $tmp = $null

    if ($noInstall) {
      Say "binary only (-NoInstall). Set up the plugins and mods later with: $prog install"
    } else {
      $ia = New-Object System.Collections.Generic.List[string]
      if ($components) { $ia.Add('--only'); $ia.Add($components) }
      foreach ($p in $pass) { $ia.Add($p) }
      if ($before) { $ia.Add('--update') }
      $ia = $ia.ToArray()
      $dry = $ia -contains '--dry-run'
      $interactive = [Environment]::UserInteractive -and -not [Console]::IsInputRedirected -and -not [Console]::IsOutputRedirected
      # hrdr's own warnings on stderr must not stop this script (5.1 turns captured stderr into errors).
      $ErrorActionPreference = 'Continue'
      if ($yes) {
        & $exe install --yes @ia
        $code = $LASTEXITCODE
      } elseif ($dry -or $interactive) {
        # hrdr install shows its plan and asks on the console.
        & $exe install @ia
        $code = $LASTEXITCODE
      } else {
        & $exe install --dry-run @ia
        $code = $LASTEXITCODE
        Say 'no console to ask on, so nothing above was installed. To install it, run:'
        $q = @($ia | ForEach-Object { if ($_ -match '^[A-Za-z0-9_./:=+-]+$') { $_ } else { "'" + ($_ -replace "'", "''") + "'" } })
        Write-Host ("    & '" + ($exe -replace "'", "''") + "' install --yes " + ($q -join ' '))
      }
      $ErrorActionPreference = 'Stop'
    }
  } catch {
    # On 5.1 a failed request says only "An error occurred while sending the request": add the cause.
    $m = $_.Exception.Message
    $b = $_.Exception.GetBaseException().Message
    if ($b -and $b -ne $m) { $m += " ($b)" }
    Write-Host $m -ForegroundColor Red
    $code = 1
  } finally {
    if ($tmp) { Remove-Item -Recurse -Force -LiteralPath $tmp -ErrorAction SilentlyContinue }
  }
  $global:LASTEXITCODE = $code
} $args
# Only when run as a file (-File): code from `irm | iex` or [scriptblock]::Create has no script name, and `exit`
# there would close the window (or end the script that ran iex).
if ((Get-PSCallStack)[0].ScriptName) { exit $LASTEXITCODE }
