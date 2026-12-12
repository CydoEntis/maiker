# Install the app on Windows.
#
#   Public repo:   irm https://raw.githubusercontent.com/<REPO>/main/install.ps1 | iex
#   Private repo:  gh api -H "Accept: application/vnd.github.raw" repos/<REPO>/contents/install.ps1 | Out-String | iex
#
# Settings (environment variables; the prefix is generic, not the app's name, ADR 0012):
#   AGENT_VERSION      a tag such as v0.1.0 (default: the latest release)
#   AGENT_INSTALL_DIR  where <app>.exe goes (default: %LOCALAPPDATA%\Programs\<app>)
#   AGENT_NO_PATH      set to 1 to leave your PATH alone
#   AGENT_NO_INTEGRATE set to 1 to leave your agents' config alone (no `<app> integrate`)
#   AGENT_FROM         a folder holding a release's files, used in place of downloading them (the
#                      release workflow tries a release this way before publishing it)
# The old prefix (MAITTY_) still works when the new name is not set.
$ErrorActionPreference = 'Stop'

# The app's command and where it is released: the only place this script names it (ADR 0008).
$app = 'maiker'
$repo = 'CydoEntis/maiker'

# The prefix of the app's environment variables, and the one it had before (still read).
$envPrefix = 'AGENT'
$oldEnvPrefix = 'MAITTY'
function Setting($name) {
    $value = [Environment]::GetEnvironmentVariable("$($envPrefix)_$name")
    if ($value) { return $value }
    [Environment]::GetEnvironmentVariable("$($oldEnvPrefix)_$name")
}
$version = Setting 'VERSION'
$from = Setting 'FROM'
$dir = if (Setting 'INSTALL_DIR') { Setting 'INSTALL_DIR' } else { Join-Path $env:LOCALAPPDATA "Programs\$app" }
$exe = "$app.exe"
# Windows on ARM runs the x64 build.
$target = 'x86_64-pc-windows-msvc'
$asset = "$app-$target.zip"
$tmp = Join-Path ([IO.Path]::GetTempPath()) ("$app-install-" + [guid]::NewGuid())
New-Item -ItemType Directory -Force $tmp | Out-Null

function Fetch($name) {
    if ($from) {
        $source = Join-Path $from $name
        if (-not (Test-Path $source)) { throw "no $name in $from" }
        Copy-Item $source (Join-Path $tmp $name)
        return
    }
    $gh = Get-Command gh -ErrorAction SilentlyContinue
    $signedIn = $false
    # Windows PowerShell 5.1 turns a native program's redirected error output into an error, which
    # 'Stop' would throw: a GitHub CLI that is not signed in must only mean "download directly".
    if ($gh) { & { $ErrorActionPreference = 'Continue'; gh auth status *> $null }; $signedIn = ($LASTEXITCODE -eq 0) }
    if ($signedIn) {
        # A private repo: the GitHub CLI brings your sign-in. A call that fails (an expired
        # sign-in, one that cannot see this repo) falls back to the direct download.
        if ($version) { gh release download $version -R $repo -p $name -D $tmp --clobber }
        else { gh release download -R $repo -p $name -D $tmp --clobber }
        if ($LASTEXITCODE -eq 0) { return }
        Write-Host "gh couldn't download $name; trying the direct download..."
    }
    $url = if ($version) { "https://github.com/$repo/releases/download/$version/$name" }
           else { "https://github.com/$repo/releases/latest/download/$name" }
    try { Invoke-WebRequest -UseBasicParsing $url -OutFile (Join-Path $tmp $name) }
    catch { throw "couldn't download $name (a private repo needs the GitHub CLI: gh auth login)" }
}

try {
    Write-Host "Downloading $app for $target..."
    Fetch $asset
    Fetch 'sha256sums.txt'

    $line = Get-Content (Join-Path $tmp 'sha256sums.txt') | Where-Object { $_ -match " $([regex]::Escape($asset))$" }
    if (-not $line) { throw "no checksum for $asset" }
    $expected = ($line -split '\s+')[0].ToLower()
    $actual = (Get-FileHash (Join-Path $tmp $asset) -Algorithm SHA256).Hash.ToLower()
    if ($expected -ne $actual) { throw "checksum mismatch for $asset" }

    Expand-Archive (Join-Path $tmp $asset) -DestinationPath $tmp -Force
    New-Item -ItemType Directory -Force $dir | Out-Null
    # Windows locks a running exe but lets it be renamed: the copy that is running (the daemon, an
    # agent's `<app> mcp`) is moved aside and goes on with its sessions. Nothing is stopped, so an
    # install never ends an agent's turn; the next `<app>` offers the restart.
    # The service and command-line tools (<app>), and the terminal UI (<app>-tui) beside it. An
    # archive from before the terminal UI was its own program has only the first.
    foreach ($program in @($app, "$app-tui")) {
        $from = Join-Path $tmp "$app-$target\$program.exe"
        if (-not (Test-Path $from)) { continue }
        $to = Join-Path $dir "$program.exe"
        $aside = $null
        if (Test-Path $to) {
            # Ones moved aside earlier go when nothing runs them; one still running keeps its name.
            Get-ChildItem $dir -Filter "$program.old*.exe" | Remove-Item -Force -ErrorAction SilentlyContinue
            $aside = Join-Path $dir "$program.old.exe"
            for ($n = 2; Test-Path $aside; $n++) { $aside = Join-Path $dir "$program.old-$n.exe" }
            Move-Item $to $aside
        }
        try { Copy-Item $from $to -Force }
        catch {
            if ($aside) { Move-Item $aside $to -Force }
            throw
        }
    }
    $installed = Join-Path $dir $exe

    # The user's PATH as stored, %VARIABLES% unexpanded (a user may have none at all), written back
    # as an expandable string so those entries keep working.
    $envKey = Get-Item 'HKCU:\Environment'
    $userPath = [string]$envKey.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
    $entries = @($userPath -split ';' | Where-Object { $_ -ne '' })
    if ((Setting 'NO_PATH') -ne '1' -and -not ($entries -contains $dir)) {
        Set-ItemProperty -Path 'HKCU:\Environment' -Name 'Path' -Type ExpandString -Value (($entries + $dir) -join ';')
        # Tell running programs (Explorer, new terminals) the environment changed.
        [Environment]::SetEnvironmentVariable("$($envPrefix)_PATH_CHANGED", '1', 'User')
        [Environment]::SetEnvironmentVariable("$($envPrefix)_PATH_CHANGED", $null, 'User')
        Write-Host "Added $dir to your PATH (new terminals pick it up)."
    }
    if (-not (($env:Path -split ';') -contains $dir)) { $env:Path = "$env:Path;$dir" }

    $installedVersion = & $installed --version
    Write-Host "Installed $installedVersion to $installed"

    # Status hooks and MCP for every agent installed here; a failure must not fail the install.
    Write-Host ""
    if ((Setting 'NO_INTEGRATE') -eq '1') {
        Write-Host "Left your agents alone ($($envPrefix)_NO_INTEGRATE=1); run '$app integrate' to connect them."
    } else {
        Write-Host "Connecting your agents (set $($envPrefix)_NO_INTEGRATE=1 to skip)..."
        # 'Stop' would turn the program's own error output into a failed install.
        & { $ErrorActionPreference = 'Continue'; & $installed integrate }
        if ($LASTEXITCODE -ne 0) { Write-Host "Warning: some agents weren't connected; run '$app integrate' to retry." }
    }

    # What is connected and what is not, so a problem shows now and not at first launch. It only
    # reports; a failing check must not fail the install.
    Write-Host ""
    Write-Host "Checking your setup ('$app doctor')..."
    & { $ErrorActionPreference = 'Continue'; & $installed doctor }

    # Another program of the same name found first on PATH?
    $first = (Get-Command $app -All -ErrorAction SilentlyContinue | Select-Object -First 1).Source
    if ($first -and ($first -ne $installed)) {
        Write-Host ""
        Write-Host "Note: '$first' comes first on your PATH (an older install, or a different tool)."
        Write-Host "Remove it, or give this one its own name in your PowerShell profile:"
        Write-Host "  Set-Alias $($app)2 '$installed'"
    }
    Write-Host ""
    Write-Host "Next: run '$app-tui' for the terminal UI. Agents that were already running load the hooks when restarted: '$app reload-agents' does it for the idle ones. '$app doctor' checks your setup."
    Write-Host "If $app was already running, just run $app-tui: it restarts the service onto the new version (agents resume)."
} finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
