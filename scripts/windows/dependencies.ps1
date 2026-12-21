param(
    [ValidateSet('Check', 'Install')][string]$Action = 'Check',
    [Parameter(Mandatory)][ValidateSet('PowerShell', 'Git', 'Neovim', 'WebView2')][string]$Component,
    [string]$LogPath
)
$ErrorActionPreference = 'Stop'

function Update-ProcessPath {
    # An installer can change PATH while this process is running.
    $env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' +
        [Environment]::GetEnvironmentVariable('Path', 'User') + ';' + $env:Path
}

function Test-Component {
    Update-ProcessPath
    switch ($Component) {
        'PowerShell' {
            $command = Get-Command pwsh.exe -ErrorAction SilentlyContinue
            if (!$command) { return $false }
            & $command.Source -NoLogo -NoProfile -NonInteractive -Command 'if ($PSVersionTable.PSVersion.Major -ge 7) { exit 0 } else { exit 1 }'
            return $LASTEXITCODE -eq 0
        }
        'Git' {
            $command = Get-Command git.exe -ErrorAction SilentlyContinue
            if (!$command) { return $false }
            & $command.Source --version | Out-Null
            if ($LASTEXITCODE -ne 0) { return $false }
            # Git for Windows supplies both programs. Ignore unrelated WSL bash shims.
            $roots = @(
                (Split-Path (Split-Path $command.Source)),
                "$env:ProgramFiles\Git",
                "$env:LOCALAPPDATA\Programs\Git"
            )
            foreach ($key in @('HKCU:\Software\GitForWindows', 'HKLM:\Software\GitForWindows')) {
                $roots += (Get-ItemProperty -LiteralPath $key -ErrorAction SilentlyContinue).InstallPath
            }
            foreach ($root in $roots) {
                if ($root -and (Test-Path -LiteralPath "$root\git-bash.exe" -PathType Leaf) -and
                    (Test-Path -LiteralPath "$root\bin\bash.exe" -PathType Leaf)) { return $true }
            }
            return $false
        }
        'Neovim' {
            $command = Get-Command nvim.exe -ErrorAction SilentlyContinue
            if (!$command) { return $false }
            $version = (& $command.Source --version | Select-Object -First 1)
            return $LASTEXITCODE -eq 0 -and $version -match '^NVIM v(0\.(1[0-9]|[2-9][0-9])\.|[1-9][0-9]*\.)'
        }
        'WebView2' {
            $client = 'Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
            foreach ($root in @('HKLM:\SOFTWARE', 'HKLM:\SOFTWARE\WOW6432Node', 'HKCU:\SOFTWARE')) {
                $version = (Get-ItemProperty -LiteralPath "$root\$client" -ErrorAction SilentlyContinue).pv
                if ($version -and $version -ne '0.0.0.0') { return $true }
            }
            return $false
        }
    }
}

try {
    if ($LogPath) { Start-Transcript -LiteralPath $LogPath -Append | Out-Null }
    if (Test-Component) { exit 0 }
    if ($Action -eq 'Check') { exit 1 }
    $winget = Get-Command winget.exe -ErrorAction SilentlyContinue
    if (!$winget) {
        throw 'Install or update App Installer from Microsoft Store, then select Retry. You can also install the selected tool yourself and select Retry.'
    }
    $packages = @{
        PowerShell = 'Microsoft.PowerShell'
        Git = 'Git.Git'
        Neovim = 'Neovim.Neovim'
        WebView2 = 'Microsoft.EdgeWebView2Runtime'
    }
    # Fixed package IDs and source; never bypass package hashes or signatures.
    $process = Start-Process -FilePath $winget.Source -ArgumentList @(
        'install', '--id', $packages[$Component], '--exact', '--source', 'winget',
        '--silent', '--disable-interactivity', '--accept-package-agreements', '--accept-source-agreements'
    ) -PassThru -NoNewWindow
    if (!$process.WaitForExit(900000)) {
        throw 'The tool installer did not finish within 15 minutes. Finish or close it, then select Retry.'
    }
    # Validation is authoritative, including winget's already-installed result.
    if (!(Test-Component)) {
        throw "$Component is not available after installation (exit $($process.ExitCode)). Check the installer log and your network connection, then select Retry. A restart can be needed."
    }
    exit 0
} catch {
    Write-Output $_.Exception.Message
    exit 2
} finally {
    if ($LogPath) { Stop-Transcript -ErrorAction SilentlyContinue | Out-Null }
}
