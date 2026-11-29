# Starts the desktop app from a built .msi, without installing it, and checks that it starts and
# that the service shipped inside it runs. What it proves and what it does not: docs/TESTING.md.
#
#   scripts/start-package.ps1 <package.msi>
#
# A folder is taken as a package already unpacked. Everything the app starts and writes is its own
# (data, config, socket, installed command, web view profile) and is gone when this ends, however
# it ends. The unpacked package and nothing else is read from the .msi: it is never installed.
param([Parameter(Mandatory)][string]$Package)
$ErrorActionPreference = 'Stop'

# How long the app must still be running, and how long its service may take to start.
$settleSeconds = 15
$unpackSeconds = 120
$stopSeconds = 10

# RUNNER_TEMP first: TEMP on a CI machine is a shortened path, which no process reports as its own.
$root = if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { [IO.Path]::GetTempPath() }
$work = Join-Path $root "start-package-$PID"
$app = $null

# The processes running a file of this check's own: the app and its service.
function Get-Ours {
    Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith("$work\", [StringComparison]::OrdinalIgnoreCase) }
}

try {
    foreach ($name in 'package', 'data', 'bin', 'webview') { New-Item -ItemType Directory -Force (Join-Path $work $name) | Out-Null }
    $source = (Resolve-Path $Package).Path
    if (Test-Path $source -PathType Container) {
        Copy-Item (Join-Path $source '*') (Join-Path $work 'package') -Recurse
    } else {
        # An admin image: the files as they would be installed, and nothing registered.
        $unpack = Start-Process msiexec.exe -ArgumentList '/a', "`"$source`"", '/qn', "TARGETDIR=`"$work\package`"" -PassThru
        # Read before it ends: PowerShell only keeps the exit code of a process whose handle it holds.
        $null = $unpack.Handle
        if (-not $unpack.WaitForExit($unpackSeconds * 1000)) { $unpack.Kill(); throw "Unpacking the package took longer than $unpackSeconds seconds." }
        if ($unpack.ExitCode -ne 0) { throw "msiexec could not unpack the package (exit code $($unpack.ExitCode))." }
    }

    $programs = @(Get-ChildItem (Join-Path $work 'package') -Recurse -Filter *.exe | Where-Object { $_.BaseName -ne 'maikerd' })
    if ($programs.Count -ne 1) { throw "Expected one program in the package beside its service, found: $($programs.Name -join ', ')" }

    $start = New-Object Diagnostics.ProcessStartInfo $programs[0].FullName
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

    Start-Sleep -Seconds $settleSeconds

    if ($app.HasExited) { throw "The app was not running after $settleSeconds seconds (exit code $($app.ExitCode))." }
    $pidFile = Get-ChildItem (Join-Path $work 'data') -Recurse -Filter *.pid | Select-Object -First 1
    if (-not $pidFile) { throw 'The app started no service: there is no pid file.' }
    $servicePid = [int](Get-Content $pidFile.FullName -Raw).Trim()
    $service = Get-Ours | Where-Object { $_.Id -eq $servicePid -and $_.Path.StartsWith("$work\bin\", [StringComparison]::OrdinalIgnoreCase) }
    if (-not $service) { throw "The pid file names $servicePid, which is not the service this package installs." }

    Write-Host "The app ran for $settleSeconds seconds (process $($app.Id)) with its own service (process $servicePid)."
} catch {
    Get-ChildItem (Join-Path $work 'data') -Recurse -File -ErrorAction SilentlyContinue | Where-Object { $_.Name -like '*.log*' } | ForEach-Object {
        Write-Host "--- $($_.Name):"
        Get-Content $_.FullName -Tail 40 | Write-Host
    }
    throw
} finally {
    # The app first, with its web view; its service outlives it by design and is ended by its file.
    if ($app -and -not $app.HasExited) { & taskkill.exe /PID $app.Id /T /F 2>&1 | Out-Null }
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
