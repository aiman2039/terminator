param([Parameter(Mandatory)][string]$Installer)
$ErrorActionPreference = 'Stop'
$destination = Join-Path $env:RUNNER_TEMP 'Terminator setup smoke'
$log = Join-Path $env:RUNNER_TEMP 'terminator-setup-smoke.log'
$process = Start-Process -FilePath $Installer -ArgumentList @(
    '/VERYSILENT', '/SP-', '/SUPPRESSMSGBOXES', '/NORESTART', '/DEPENDENCIES=none',
    "/DIR=`"$destination`"", "/LOG=`"$log`""
) -PassThru -Wait
if ($process.ExitCode -ne 0) { throw "Setup failed: $($process.ExitCode). See $log" }
foreach ($name in @('terminator.exe', 'terminator-daemon.exe', 'terminator-hook.exe', 'WinSparkle.dll', 'unins000.exe')) {
    if (!(Test-Path -LiteralPath (Join-Path $destination $name))) { throw "Missing installed file: $name" }
}
# An upgrade must use the same directory and must not create a second app.
$process = Start-Process -FilePath $Installer -ArgumentList @(
    '/VERYSILENT', '/SP-', '/SUPPRESSMSGBOXES', '/NORESTART', '/DEPENDENCIES=none',
    "/DIR=`"$destination`""
) -PassThru -Wait
if ($process.ExitCode -ne 0) { throw "Second setup failed: $($process.ExitCode)" }
$process = Start-Process -FilePath (Join-Path $destination 'unins000.exe') -ArgumentList @(
    '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART'
) -PassThru -Wait
if ($process.ExitCode -ne 0) { throw "Uninstall failed: $($process.ExitCode)" }
if (Test-Path -LiteralPath (Join-Path $destination 'terminator.exe')) { throw 'Uninstall left the GUI executable behind.' }
