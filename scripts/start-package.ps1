# Starts the desktop app from a built .msi or -setup.exe and checks that it starts and
# that the service shipped inside it runs. What it proves and what it does not: docs/TESTING.md.
#
#   scripts/start-package.ps1 <package.msi | package-setup.exe> [-Over <older-setup.exe>]
#
# With -Over, the older setup.exe is installed first and the package then updates it the way the app's
# updater does, which also has to leave the new program in the older one's folder.
#
# A folder is taken as a package already unpacked. Everything the app starts and writes is its own
# (data, config, socket, installed command, web view profile) and is gone when this ends, however
# it ends. An .msi is unpacked and never installed. A setup.exe has no such way: it is installed, into
# this check's own folder, and uninstalled again. That also registers it for the user, so only a CI
# machine may do it: on a person's own computer it would take the place of their Maiker.
param([Parameter(Mandatory)][string]$Package, [string]$Over)
$ErrorActionPreference = 'Stop'

# How long the app must still be running, and how long its service may take to start.
$settleSeconds = 15
# After a failure, how much longer to watch, only to say whether the service came up late or never.
$lateSeconds = 45
$unpackSeconds = 120
$stopSeconds = 10

# RUNNER_TEMP first: TEMP on a CI machine is a shortened path, which no process reports as its own.
$root = if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { [IO.Path]::GetTempPath() }
$work = Join-Path $root "start-package-$PID"
$app = $null
$uninstaller = $null

# The processes running a file of this check's own: the app and its service.
function Get-Ours {
    Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith("$work\", [StringComparison]::OrdinalIgnoreCase) }
}

# What the app's updater gives a setup.exe (`installMode` passive in tauri.conf.json), but for the restart.
$updaterArguments = '/P', '/UPDATE'

function Invoke-Installer([string]$Installer, [string[]]$Arguments) {
    $install = Start-Process $Installer -ArgumentList $Arguments -PassThru
    # Read before it ends: PowerShell only keeps the exit code of a process whose handle it holds.
    $null = $install.Handle
    if (-not $install.WaitForExit($unpackSeconds * 1000)) { $install.Kill(); throw "$Installer took longer than $unpackSeconds seconds." }
    if ($install.ExitCode -ne 0) { throw "$Installer failed (exit code $($install.ExitCode))." }
}

# The one program in the package, beside its service.
function Get-Program {
    $programs = @(Get-ChildItem (Join-Path $work 'package') -Recurse -Filter *.exe | Where-Object { $_.BaseName -notin 'maikerd', 'uninstall' })
    if ($programs.Count -ne 1) { throw "Expected one program in the package beside its service, found: $($programs.Name -join ', ')" }
    $programs[0]
}

# What a failed start leaves to read: whether the service came up late, what of ours runs and with
# which window (a message box names itself), the files the app wrote, every log, and the web view
# runtime the app needs. A release machine is gone once its job ends, so this is all there is.
function Write-Diagnosis {
    $data = Join-Path $work 'data'
    $deadline = (Get-Date).AddSeconds($lateSeconds)
    while (-not (Get-ChildItem $data -Recurse -Filter *.pid -ErrorAction SilentlyContinue) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 500 }
    $late = Get-ChildItem $data -Recurse -Filter *.pid -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($late) { Write-Host "A pid file appeared $([int]((Get-Date) - $started).TotalSeconds) seconds after the app started: $($late.FullName)" }
    else { Write-Host "No pid file $($settleSeconds + $lateSeconds) seconds after the app started." }
    Write-Host '--- our processes:'
    Get-Ours | ForEach-Object { Write-Host "$($_.Id) $($_.Path) window '$($_.MainWindowTitle)' cpu $($_.CPU)s" }
    if ($app.HasExited) { Write-Host "The app ended (exit code $($app.ExitCode))." }
    Write-Host '--- files:'
    Get-ChildItem $work -Recurse -File -ErrorAction SilentlyContinue | Where-Object { $_.FullName -notlike "$work\package\*" -and $_.FullName -notlike "$work\webview\*" } |
        ForEach-Object { Write-Host "$($_.FullName.Substring($work.Length + 1)) $($_.Length)" }
    Get-ChildItem $work -Recurse -File -ErrorAction SilentlyContinue | Where-Object { $_.Name -like '*.log*' -and $_.FullName -notlike "$work\webview\*" } | ForEach-Object {
        Write-Host "--- $($_.FullName.Substring($work.Length + 1)):"
        Get-Content $_.FullName -Tail 80 | Write-Host
    }
    $webView = Get-ItemProperty 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}' -ErrorAction SilentlyContinue
    Write-Host "Web view runtime: $(if ($webView) { $webView.pv } else { 'not found' })"
}

try {
    foreach ($name in 'package', 'data', 'bin', 'webview') { New-Item -ItemType Directory -Force (Join-Path $work $name) | Out-Null }
    $source = (Resolve-Path $Package).Path
    if (Test-Path $source -PathType Container) {
        Copy-Item (Join-Path $source '*') (Join-Path $work 'package') -Recurse
    } elseif ($source -like '*.exe') {
        if (-not $env:CI) { throw 'A setup.exe is only tried on a CI machine: it would register itself in place of your Maiker.' }
        # `/D` is last and unquoted, whatever is in the path: the installer reads the rest of the line.
        $first = if ($Over) { (Resolve-Path $Over).Path } else { $source }
        Invoke-Installer $first '/S', "/D=$work\package"
        $uninstaller = Join-Path $work 'package\uninstall.exe'
        if (-not (Test-Path $uninstaller)) { throw 'The installer put no uninstaller in the folder it was given.' }
        if ($Over) {
            $older = Get-Program
            # Read now: the same path holds the newer program afterwards.
            $olderHash = (Get-FileHash $older.FullName).Hash
            $olderVersion = $older.VersionInfo.ProductVersion
            Invoke-Installer $source $updaterArguments
            $newer = Get-Program
            if ((Get-FileHash $newer.FullName).Hash -eq $olderHash) { throw 'The update left the older program where it was.' }
            $expected = (Get-Item $source).VersionInfo.ProductVersion.Trim()
            $installed = $newer.VersionInfo.ProductVersion.Trim()
            if ($installed -ne $expected) { throw "The update left version $installed, not $expected." }
            Write-Host "Updated $olderVersion to $installed in its own folder."
        }
    } else {
        # An admin image: the files as they would be installed, and nothing registered.
        Invoke-Installer 'msiexec.exe' '/a', "`"$source`"", '/qn', "TARGETDIR=`"$work\package`""
    }

    $program = Get-Program
    $start = New-Object Diagnostics.ProcessStartInfo $program.FullName
    $start.UseShellExecute = $false
    $start.WorkingDirectory = $work
    $start.EnvironmentVariables.Remove('AGENT_PANE_TOKEN')
    $start.EnvironmentVariables['AGENT_DATA_DIR'] = "$work\data"
    $start.EnvironmentVariables['AGENT_CONFIG'] = "$work\config.toml"
    $start.EnvironmentVariables['AGENT_SOCKET'] = "start-package-$PID"
    $start.EnvironmentVariables['AGENT_INSTALL_DIR'] = "$work\bin"
    $start.EnvironmentVariables['AGENT_NO_PATH'] = '1'
    $start.EnvironmentVariables['WEBVIEW2_USER_DATA_FOLDER'] = "$work\webview"
    $app = [Diagnostics.Process]::Start($start)
    $started = Get-Date

    Start-Sleep -Seconds $settleSeconds

    if ($app.HasExited) { throw "The app was not running after $settleSeconds seconds (exit code $($app.ExitCode))." }
    $pidFile = Get-ChildItem (Join-Path $work 'data') -Recurse -Filter *.pid | Select-Object -First 1
    if (-not $pidFile) { throw 'The app started no service: there is no pid file.' }
    $servicePid = [int](Get-Content $pidFile.FullName -Raw).Trim()
    $service = Get-Ours | Where-Object { $_.Id -eq $servicePid -and $_.Path.StartsWith("$work\bin\", [StringComparison]::OrdinalIgnoreCase) }
    if (-not $service) { throw "The pid file names $servicePid, which is not the service this package installs." }

    Write-Host "The app ran for $settleSeconds seconds (process $($app.Id)) with its own service (process $servicePid)."
} catch {
    $failure = $_
    # Said before the error is thrown on, and never in its place: a fault in saying it is only noted.
    try { if ($app) { Write-Diagnosis } } catch { Write-Host "Saying why failed too: $_" }
    throw $failure
} finally {
    # The app first, with its web view; its service outlives it by design and is ended by its file.
    if ($app -and -not $app.HasExited) { & taskkill.exe /PID $app.Id /T /F 2>&1 | Out-Null }
    if ($uninstaller -and (Test-Path $uninstaller)) {
        Get-Ours | Stop-Process -Force -ErrorAction SilentlyContinue
        $uninstall = Start-Process $uninstaller -ArgumentList '/S' -PassThru
        $null = $uninstall.WaitForExit($unpackSeconds * 1000)
    }
    $deadline = (Get-Date).AddSeconds($stopSeconds)
    do {
        $left = @(Get-Ours)
        $left | Stop-Process -Force -ErrorAction SilentlyContinue
        if ($left.Count -gt 0) { Start-Sleep -Milliseconds 200 }
    } while ($left.Count -gt 0 -and (Get-Date) -lt $deadline)
    # The web view lets go of its profile a moment after it ends.
    while ((Test-Path $work) -and (Get-Date) -lt $deadline) {
        Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
        if (Test-Path $work) { Start-Sleep -Milliseconds 200 }
    }
    if ($left.Count -gt 0) { Write-Host "Still running: $($left.Path -join ', ')"; exit 1 }
    # taskkill's own exit code is not the result of this check.
    $global:LASTEXITCODE = 0
}
