# Run before building the GUI: its public update key is compiled into the app.
$ErrorActionPreference = 'Stop'
if (!$env:SPARKLE_PUBLIC_ED_KEY) { throw 'SPARKLE_PUBLIC_ED_KEY is required for Windows releases.' }
$key = [Convert]::FromBase64String($env:SPARKLE_PUBLIC_ED_KEY)
if ($key.Length -ne 32) { throw 'SPARKLE_PUBLIC_ED_KEY must contain a 32-byte Ed25519 public key.' }
$cache = Join-Path $env:RUNNER_TEMP 'winsparkle'
$archive = Join-Path $env:RUNNER_TEMP 'WinSparkle-0.9.4.zip'
Invoke-WebRequest 'https://github.com/vslavik/winsparkle/releases/download/v0.9.4/WinSparkle-0.9.4.zip' -OutFile $archive
if ((Get-FileHash $archive -Algorithm SHA256).Hash -ne '6037df37fc263bd1650a1c4949681a9d40ffe991d01f35892a406cb5d103c976') {
    throw 'WinSparkle archive checksum mismatch.'
}
Expand-Archive -LiteralPath $archive -DestinationPath $cache -Force
"WINSPARKLE_DIR=$(Join-Path $cache 'WinSparkle-0.9.4')" | Out-File $env:GITHUB_ENV -Append -Encoding utf8
$compiler = 'C:\Program Files (x86)\Inno Setup 6\ISCC.exe'
if (!(Test-Path -LiteralPath $compiler)) { throw 'Install Inno Setup 6 before building the Windows package.' }
"INNO_SETUP_COMPILER=$compiler" | Out-File $env:GITHUB_ENV -Append -Encoding utf8
