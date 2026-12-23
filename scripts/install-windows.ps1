<#
.SYNOPSIS
Installs or updates Asciicker for the current user. Needs neither WSL nor an administrator.

.DESCRIPTION
The game goes to %LOCALAPPDATA%\Asciicker, which is added to the PATH of the user, so that the
command asciicker starts it.

.PARAMETER Build
Compile the source instead of downloading the latest release. This also happens when there is
no release. Needs Git for Windows and Rust from https://rustup.rs.

.PARAMETER WithNumabe
Add the Numabe town and its editor (1.7 GB). Needs Git and Python.

.PARAMETER NoLaunch
Do not start the game afterwards.
#>
param(
    [switch]$Build,
    [switch]$WithNumabe,
    [switch]$NoLaunch
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$repository = 'https://github.com/rikiyanai/asciicker-rust-port'
$runtime = 'https://github.com/rikiyanai/AsciickerY92-CP437-runtime.git'
$installRoot = Join-Path $env:LOCALAPPDATA 'Asciicker'
$program = Join-Path $installRoot 'asciicker.exe'

function Invoke-Tool([string]$tool, [string[]]$arguments) {
    # Programs report progress on stderr, which must not count as an error.
    $ErrorActionPreference = 'Continue'
    & $tool @arguments
    if ($LASTEXITCODE -ne 0) { throw "$tool $($arguments -join ' ') failed with code $LASTEXITCODE." }
}

function Get-Tool([string]$name, [string]$hint) {
    $command = Get-Command $name -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if (!$command) { throw "This needs $name. $hint" }
    return $command.Source
}

function Install-Release {
    if (![Environment]::Is64BitOperatingSystem) { return $false }
    $archive = 'asciicker-windows-x86_64.zip'
    $scratch = Join-Path ([IO.Path]::GetTempPath()) ('asciicker-' + [Guid]::NewGuid())
    New-Item -ItemType Directory -Path $scratch | Out-Null
    try {
        [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
        try {
            foreach ($file in $archive, "$archive.sha256") {
                Invoke-WebRequest -UseBasicParsing -Uri "$repository/releases/latest/download/$file" -OutFile (Join-Path $scratch $file)
            }
        } catch { return $false }
        $expected = ((Get-Content (Join-Path $scratch "$archive.sha256") -Raw) -split '\s+')[0]
        # Get-FileHash and Expand-Archive are missing when PowerShell 5 is started from PowerShell 7.
        $bytes = [IO.File]::ReadAllBytes((Join-Path $scratch $archive))
        $actual = [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($bytes)).Replace('-', '')
        if ($actual -ne $expected) {
            throw "The download $archive is damaged."
        }
        $unpacked = Join-Path $scratch 'game'
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        [IO.Compression.ZipFile]::ExtractToDirectory((Join-Path $scratch $archive), $unpacked)
        # Older releases have only the first two.
        $items = 'assets', 'asciicker.exe', 'data', 'asciiid.exe', 'xp_sprite_editor.exe', 'source_layer_contract_viewer.exe' | Where-Object { Test-Path -LiteralPath (Join-Path $unpacked $_) }
        foreach ($item in $items) {
            $old = Join-Path $installRoot $item
            if (Test-Path -LiteralPath $old) { Remove-Item -LiteralPath $old -Recurse -Force }
            Move-Item -LiteralPath (Join-Path $unpacked $item) -Destination $old
        }
        return $true
    } finally {
        Remove-Item -LiteralPath $scratch -Recurse -Force
    }
}

function Install-FromSource {
    $git = Get-Tool 'git' 'Install Git for Windows from https://git-scm.com.'
    Get-Tool 'cargo' 'Install Rust from https://rustup.rs.' | Out-Null
    # git.exe lies in cmd or bin of Git for Windows. The bash of the PATH may be that of WSL.
    $bash = Join-Path (Split-Path (Split-Path $git)) 'bin\bash.exe'
    if (!(Test-Path -LiteralPath $bash)) { throw "There is no $bash. Install Git for Windows from https://git-scm.com." }

    $source = ''
    if ($PSScriptRoot) { $source = Split-Path $PSScriptRoot }
    if (!$source -or !(Test-Path -LiteralPath (Join-Path $source 'scripts\package.sh'))) {
        $source = Join-Path $installRoot 'source'
        if (Test-Path -LiteralPath (Join-Path $source '.git')) {
            Invoke-Tool $git @('-C', $source, 'pull', '--ff-only')
        } else {
            Invoke-Tool $git @('clone', '--depth', '1', "$repository.git", $source)
        }
    }
    $script = (Join-Path $source 'scripts\package.sh').Replace('\', '/')
    Invoke-Tool $bash @($script, $installRoot.Replace('\', '/'))
}

function Add-Numabe {
    $git = Get-Tool 'git' 'Install Git for Windows from https://git-scm.com.'
    $python = Get-Tool 'python' 'Install Python from https://www.python.org.'
    $town = Join-Path $installRoot 'runtime'
    if (Test-Path -LiteralPath (Join-Path $town '.git')) {
        Invoke-Tool $git @('-C', $town, 'pull', '--ff-only')
    } else {
        Invoke-Tool $git @('-c', 'core.longpaths=true', 'clone', '--depth', '1', '--filter=blob:none', '--sparse', $runtime, $town)
        Invoke-Tool $git @('-C', $town, 'config', 'core.longpaths', 'true')
        Invoke-Tool $git @('-C', $town, 'sparse-checkout', 'set', 'numabe', 'tools')
    }
    $environment = Join-Path $town '.venv'
    Invoke-Tool $python @('-m', 'venv', $environment)
    Invoke-Tool (Join-Path $environment 'Scripts\python.exe') @('-m', 'pip', 'install', '-q', '-r', (Join-Path $town 'numabe\requirements-editor.txt'))
}

New-Item -ItemType Directory -Path $installRoot -Force | Out-Null
if ($Build -or !(Install-Release)) {
    Write-Host 'Compiling the game. This takes several minutes.'
    Install-FromSource
}
if ($WithNumabe) { Add-Numabe }
Invoke-Tool $program @('check')

$userPath = [string][Environment]::GetEnvironmentVariable('Path', 'User')
if (@($userPath -split ';') -notcontains $installRoot) {
    [Environment]::SetEnvironmentVariable('Path', ($userPath.TrimEnd(';') + ';' + $installRoot).TrimStart(';'), 'User')
}
if (@($env:Path -split ';') -notcontains $installRoot) { $env:Path += ';' + $installRoot }
Write-Host 'Installed. Use asciicker to play, or asciicker launcher for the menu.'
if (!$NoLaunch) { & $program }
