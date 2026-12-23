<#
.SYNOPSIS
Prepares this computer for building Patchbay.

.DESCRIPTION
1. Puts the .NET SDK that global.json asks for into the folder .dotnet of this repository, with the
   install script of Microsoft. It says what it downloads and from where, and asks first. It needs no
   administrator rights and changes nothing else on the computer: not the PATH, and no other .NET. To
   undo it, delete .dotnet.
2. Looks for Rust and for the C++ build tools, and says how to get them. It does not install them.
3. With -Build, compiles the workspace.

What is there already is not downloaded again, so the script can be run as often as you like.

.PARAMETER Yes
Does not ask before the download.

.PARAMETER Build
Compiles all crates, the mod runtime, the mod API and the files for authors. Patchbay.Game uses
.dev\StageTour.dll if you have made it from the installed game, see README.md. The game is not needed.

.EXAMPLE
powershell -ExecutionPolicy Bypass -File scripts\setup.ps1 -Build
#>
param(
    [switch] $Yes,
    [switch] $Build
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2

$root = Split-Path $PSScriptRoot -Parent
$folder = Join-Path $root '.dotnet'
$dotnet = Join-Path $folder 'dotnet.exe'
$installer = 'https://dot.net/v1/dotnet-install.ps1'

function Start-Step([string] $text) { Write-Host "`n== $text" -ForegroundColor Cyan }

# Runs a program. Only its exit code says whether it worked: if this script writes into a file, Windows
# PowerShell takes every line for an error that a program writes to its error output, and cargo writes
# everything there.
function Invoke-Program([string] $program, [string[]] $options) {
    $ErrorActionPreference = 'Continue'
    & $program @options
}

# The newest SDK in .dotnet that global.json accepts, or nothing. "latestFeature" means: the first two
# numbers are the same, and the third one is not smaller.
function Find-Sdk([version] $wanted) {
    if (-not (Test-Path -LiteralPath $dotnet)) { return }
    Get-ChildItem -LiteralPath (Join-Path $folder 'sdk') -Directory -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -match '^\d+\.\d+\.\d+$' -and (Test-Path -LiteralPath (Join-Path $_.FullName 'dotnet.dll')) } |
        ForEach-Object { [version] $_.Name } |
        Where-Object { $_.Major -eq $wanted.Major -and $_.Minor -eq $wanted.Minor -and $_.Build -ge $wanted.Build } |
        Sort-Object | Select-Object -Last 1
}

function Test-Microsoft([string] $file) {
    $signature = Get-AuthenticodeSignature -LiteralPath $file
    $signature.Status -eq 'Valid' -and $signature.SignerCertificate.Subject -match '(^|, )O=Microsoft Corporation(,|$)'
}

function Test-Agreement {
    if ($Yes) { return $true }
    # Without somebody to ask, for example in a script, the answer is no.
    try { (Read-Host 'Continue? [y/N]') -match '^\s*y(es)?\s*$' } catch { $false }
}

function Install-Sdk([version] $wanted) {
    Write-Host "The .NET SDK $wanted is not in $folder yet. This downloads:"
    Write-Host "  1. $installer"
    Write-Host '     The install script of Microsoft. It is only run if it has the signature of Microsoft.'
    Write-Host "  2. The .NET SDK $wanted for Windows x64, which that script gets from"
    Write-Host '     https://builds.dotnet.microsoft.com or https://ci.dot.net, both of Microsoft.'
    Write-Host "It is unpacked to $folder and needs about 800 MB there."
    if (-not (Test-Agreement)) {
        throw 'Nothing was downloaded. Run this again and answer y, or use -Yes.'
    }
    $work = Join-Path ([IO.Path]::GetTempPath()) "patchbay-setup-$([Guid]::NewGuid().ToString('N'))"
    New-Item -ItemType Directory $work | Out-Null
    try {
        $script = Join-Path $work 'dotnet-install.ps1'
        # Windows PowerShell does not always offer TLS 1.2 by itself, and its progress bar is very slow.
        [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
        $ProgressPreference = 'SilentlyContinue'
        Invoke-WebRequest -UseBasicParsing -Uri $installer -OutFile $script
        if (-not (Test-Microsoft $script)) { throw "$installer is not signed by Microsoft, so it was not run." }
        # The game is a program for x64, also on a computer with an ARM processor.
        & $script -Version "$wanted" -InstallDir $folder -Architecture x64 -NoPath | Out-Host
    } finally {
        Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
    }
    if (-not (Find-Sdk $wanted)) { throw "The .NET SDK $wanted is still not complete in $folder. The reason may be above." }
}

# What is wrong with Rust and how to solve it, or nothing.
function Get-RustProblem {
    $get = 'Get it from https://rustup.rs and take the standard choice. Then open a new window and run this again.'
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue) -or -not (Get-Command rustc -ErrorAction SilentlyContinue)) {
        return "Rust is missing. $get"
    }
    $about = (Invoke-Program rustc '-vV') -join "`n"
    if ($LASTEXITCODE -ne 0 -or $about -notmatch '(?m)^release: (\d+\.\d+\.\d+)') { return "Rust does not work. $get" }
    $found = $Matches[1]
    $needed = [regex]::Match([IO.File]::ReadAllText((Join-Path $root 'Cargo.toml')), '(?m)^rust-version\s*=\s*"([\d.]+)"').Groups[1].Value
    if ($about -notmatch '(?m)^host: x86_64-pc-windows-msvc\s*$') {
        return 'Rust compiles for another system. Run: rustup default stable-x86_64-pc-windows-msvc'
    }
    if ([version] $found -lt [version] $needed) { return "Rust is $found, but Patchbay needs $needed. Run: rustup update stable" }
    Write-Host "Rust $found"
}

# Rust uses the linker of Visual Studio, and some crates contain C.
function Test-BuildTools {
    $finder = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (-not (Test-Path -LiteralPath $finder)) { return $false }
    [bool] (Invoke-Program $finder '-products', '*', '-prerelease', '-latest', '-property', 'installationPath',
        '-requires', 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64')
}

# Where cargo puts what it compiles. Cargo writes UTF-8, but Windows PowerShell reads it with the code page
# of the console, which damages a path with letters such as accents.
function Get-Output {
    $encoding = [Console]::OutputEncoding
    try {
        [Console]::OutputEncoding = New-Object Text.UTF8Encoding $false
        (Invoke-Program cargo 'metadata', '--format-version', '1', '--no-deps' | ConvertFrom-Json).target_directory
    } finally {
        [Console]::OutputEncoding = $encoding
    }
}

function Build-Project([string] $project, [string[]] $options = @()) {
    Invoke-Program $dotnet (@('build', (Join-Path $root $project), '--artifacts-path', $managed) + $options)
    if ($LASTEXITCODE -ne 0) { throw "$project cannot be compiled. The reason is above." }
}

$before = @{}
$variables = 'DOTNET_NOLOGO', 'DOTNET_CLI_TELEMETRY_OPTOUT', 'DOTNET_GENERATE_ASPNET_CERTIFICATE'
foreach ($name in $variables) { $before[$name] = [Environment]::GetEnvironmentVariable($name) }
# Cargo and .NET look for their settings from the current folder on.
Push-Location -LiteralPath $root
try {
    $env:DOTNET_NOLOGO = '1'
    $env:DOTNET_CLI_TELEMETRY_OPTOUT = '1'
    $env:DOTNET_GENERATE_ASPNET_CERTIFICATE = 'false'

    Start-Step '.NET'
    $wanted = [version] ([IO.File]::ReadAllText((Join-Path $root 'global.json')) | ConvertFrom-Json).sdk.version
    if (-not (Find-Sdk $wanted)) { Install-Sdk $wanted }
    $version = Invoke-Program $dotnet '--version'
    if ($LASTEXITCODE -ne 0) { throw "The .NET SDK in $folder does not work. Delete that folder and run this again." }
    Write-Host ".NET SDK $version in $folder"

    Start-Step 'Rust'
    $problem = Get-RustProblem
    if ($problem) { Write-Warning $problem }
    if (Test-BuildTools) { Write-Host 'C++ build tools of Visual Studio' } else {
        Write-Warning ('The C++ build tools of Visual Studio were not found. The installer of Rust offers them. They are also at ' +
            'https://visualstudio.microsoft.com/visual-cpp-build-tools/, under "Desktop development with C++".')
    }

    if ($Build) {
        if ($problem) { throw 'Nothing was compiled, because Rust is not ready.' }
        Start-Step 'Compiling the crates'
        Invoke-Program cargo 'build', '--workspace'
        if ($LASTEXITCODE -ne 0) { throw 'The crates cannot be compiled. The reason is above.' }
        $output = Get-Output
        $managed = Join-Path $output 'managed'

        Start-Step 'Compiling the mod runtime and the files for authors'
        Build-Project 'managed\Patchbay.Runtime\Patchbay.Runtime.csproj'
        Build-Project 'sdk\Patchbay.Sdk.Generator\Patchbay.Sdk.Generator.csproj'
        $bindings = Join-Path $root '.dev\StageTour.dll'
        if (-not (Test-Path -LiteralPath $bindings)) {
            $bindings = Join-Path $managed 'StageTour.dll'
            Invoke-Program cargo 'run', '-p', 'patchbay-bindgen', '--example', 'reference', '--', 'build',
                (Join-Path $root 'managed\StageTour.txt'), $bindings
            if ($LASTEXITCODE -ne 0) { throw 'StageTour.dll cannot be made. The reason is above.' }
        }
        Build-Project 'managed\Patchbay.Game\Patchbay.Game.csproj' "-p:StageTour=$bindings"
        Write-Host "`nEverything is in $output. scripts\package.ps1 makes the program for players." -ForegroundColor Green
    } elseif (-not $problem) {
        Write-Host "`nReady. Use -Build to compile everything, or cargo and dotnet as usual." -ForegroundColor Green
    }
} catch {
    Write-Host "`n$_" -ForegroundColor Red
    exit 1
} finally {
    Pop-Location
    foreach ($name in $variables) { [Environment]::SetEnvironmentVariable($name, $before[$name]) }
}
