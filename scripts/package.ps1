<#
.SYNOPSIS
Builds everything in release mode and puts the complete program into one folder.

.DESCRIPTION
    Patchbay.exe            for players
    README.txt              how to start it, and what Windows may say about it
    THIRD-PARTY.txt         licenses of the libraries that are inside of the programs
    components\             what the game loads: loader, version.dll, runtime, mod API, .NET
    components\sdk\         what the projects of mods need
    tools\patchbay.exe      for authors and registries

Nothing of the game gets into it. The bindings are only needed to compile Patchbay.Game.dll.

.PARAMETER Target
The folder, by default dist\Patchbay. The package that is in it already is replaced.

.PARAMETER Registry
Address of the registry the program uses if the player names no other one.

.PARAMETER RegistryKey
Public key of that registry. Several keys are separated by commas.

.PARAMETER Bindings
Another StageTour.dll to compile with, such as the one "patchbay bindings" makes from the installed game. By
default it is made from managed\StageTour.txt, which gives the same result and works without the game.

.PARAMETER NoCli
Leaves out tools\patchbay.exe.

.EXAMPLE
scripts\package.ps1 -Registry https://mods.example/v1/ -RegistryKey <key>
#>
param(
    [string] $Target,
    [string] $Registry,
    [string] $RegistryKey,
    [string] $Bindings,
    [switch] $NoCli
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2

$root = Split-Path $PSScriptRoot -Parent
$dotnet = Join-Path $root '.dotnet\dotnet.exe'
if (-not $Target) { $Target = Join-Path $root 'dist\Patchbay' }
$Target = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Target).TrimEnd('\')
$new = "$Target.unfinished"

function Start-Step([string] $text) { Write-Host "`n== $text" -ForegroundColor Cyan }

function Copy-To([string] $from, [string] $to) {
    if (-not (Test-Path -LiteralPath $from)) { throw "$from is missing." }
    New-Item -ItemType Directory -Force (Split-Path $to -Parent) | Out-Null
    Copy-Item -LiteralPath $from $to
}

# Where cargo puts what it compiles. Cargo writes UTF-8, but Windows PowerShell reads it with the code page
# of the console, which damages a path with letters such as accents.
function Get-Output {
    $encoding = [Console]::OutputEncoding
    try {
        [Console]::OutputEncoding = New-Object Text.UTF8Encoding $false
        $about = & cargo metadata --format-version 1 --no-deps
        if ($LASTEXITCODE -ne 0) { throw 'Cargo cannot read the workspace.' }
        ($about | ConvertFrom-Json).target_directory
    } finally {
        [Console]::OutputEncoding = $encoding
    }
}

# A StageTour.dll with only the names that are used here, and no code.
function Build-Bindings {
    $dll = Join-Path $managed 'StageTour.dll'
    New-Item -ItemType Directory -Force $managed | Out-Null
    & cargo run --release --config $short -p patchbay-bindgen --example reference -- `
        build (Join-Path $root 'managed\StageTour.txt') $dll | Out-Host
    if ($LASTEXITCODE -ne 0) { throw 'StageTour.dll cannot be made. The reason is above.' }
    $dll
}

# Returns the folder with the result. Everything the compiler writes stays out of the sources.
function Build-Project([string] $project, [string[]] $options) {
    $name = [IO.Path]::GetFileNameWithoutExtension($project)
    # Embedded debug information gives line numbers in the logs of players. It has the names of all
    # sources, so these must not say where the folders are on this computer.
    & $dotnet build (Join-Path $root $project) -c Release --no-incremental --artifacts-path $managed `
        -p:DebugType=embedded "-p:PathMap=$managed=/obj%2c$root=/patchbay" -p:EnableSourceLink=false `
        @options | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "$name cannot be compiled. The reason is above." }
    Join-Path $managed "bin\$name\release"
}

function Build-Crates([string[]] $names) {
    $packages = $names | ForEach-Object { '-p', $_ }
    & cargo build --release --config $short @packages
    if ($LASTEXITCODE -ne 0) { throw "$($names -join ', ') cannot be compiled. The reason is above." }
}

# Where in the file something is that has this address in memory.
function Find-Offset([byte[]] $bytes, [uint32] $address) {
    $header = [BitConverter]::ToInt32($bytes, 0x3c)
    $table = $header + 24 + [BitConverter]::ToUInt16($bytes, $header + 20)
    for ($i = 0; $i -lt [BitConverter]::ToUInt16($bytes, $header + 6); $i++) {
        $section = $table + 40 * $i
        $start = [BitConverter]::ToUInt32($bytes, $section + 12)
        $size = [BitConverter]::ToUInt32($bytes, $section + 16)
        if ($address -ge $start -and $address -lt $start + $size) {
            return $address - $start + [BitConverter]::ToUInt32($bytes, $section + 20)
        }
    }
}

# Where in the file one of the tables of a program or DLL is, and its size. Nothing if it has none.
function Find-Table([byte[]] $bytes, [int] $number) {
    $header = [BitConverter]::ToInt32($bytes, 0x3c)
    # The list of tables starts later in 64-bit files.
    $list = if ([BitConverter]::ToUInt16($bytes, $header + 24) -eq 0x20b) { 112 } else { 96 }
    $entry = $header + 24 + $list + 8 * $number
    $address = [BitConverter]::ToUInt32($bytes, $entry)
    if ($address -ne 0) {
        Find-Offset $bytes $address
        [BitConverter]::ToUInt32($bytes, $entry + 4)
    }
}

# The DLLs a program or DLL asks Windows for.
function Get-Imports([byte[]] $bytes) {
    $entry, $null = Find-Table $bytes 1
    if ($null -eq $entry) { return }
    for (; ; $entry += 20) {
        $name = [BitConverter]::ToUInt32($bytes, $entry + 12)
        if ($name -eq 0) { return }
        $start = Find-Offset $bytes $name
        $end = [Array]::IndexOf($bytes, [byte] 0, $start)
        [Text.Encoding]::ASCII.GetString($bytes, $start, $end - $start)
    }
}

# The debug information inside a .NET DLL, unpacked. One character is one byte, as in $latin.
function Get-DebugInfo([byte[]] $bytes) {
    $entry, $size = Find-Table $bytes 6
    if ($null -eq $entry) { return '' }
    for ($end = $entry + $size; $entry -lt $end; $entry += 28) {
        if ([BitConverter]::ToUInt32($bytes, $entry + 12) -ne 17) { continue }
        # Before the packed part are four letters and the size.
        $length = [BitConverter]::ToUInt32($bytes, $entry + 16) - 8
        $start = [BitConverter]::ToUInt32($bytes, $entry + 24) + 8
        $packed = [IO.MemoryStream]::new($bytes, $start, $length)
        $unpacked = [IO.MemoryStream]::new()
        [IO.Compression.DeflateStream]::new($packed, [IO.Compression.CompressionMode]::Decompress).CopyTo($unpacked)
        return $latin.GetString($unpacked.ToArray())
    }
    ''
}

# Whether a program or DLL says where your user folder is, and with it the name of your account.
function Test-Account([byte[]] $bytes) {
    $text = $latin.GetString($bytes)
    foreach ($path in $env:USERPROFILE, $env:USERPROFILE.Replace('\', '/')) {
        foreach ($encoding in [Text.Encoding]::UTF8, [Text.Encoding]::Unicode) {
            $form = $latin.GetString($encoding.GetBytes($path))
            if ($text.IndexOf($form, [StringComparison]::OrdinalIgnoreCase) -ge 0) { return $true }
        }
    }
    # Here every folder of a path is on its own, after a byte with its length.
    $name = [Text.Encoding]::UTF8.GetBytes((Split-Path $env:USERPROFILE -Leaf))
    $form = [char] $name.Length + $latin.GetString($name)
    (Get-DebugInfo $bytes).IndexOf($form, [StringComparison]::OrdinalIgnoreCase) -ge 0
}

$latin = [Text.Encoding]::GetEncoding(28591)
$before = @{}
$variables = 'PATCHBAY_REGISTRY', 'PATCHBAY_REGISTRY_KEY', 'RUSTFLAGS', 'CFLAGS', 'CC_SHELL_ESCAPED_FLAGS',
    'DOTNET_NOLOGO', 'DOTNET_CLI_TELEMETRY_OPTOUT', 'DOTNET_GENERATE_ASPNET_CERTIFICATE'
foreach ($name in $variables) { $before[$name] = [Environment]::GetEnvironmentVariable($name) }
# Cargo looks for .cargo\config.toml from the current folder on.
Push-Location -LiteralPath $root
try {
    Start-Step 'Looking for the tools'
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
        throw 'Rust is missing. Install it from https://rustup.rs.'
    }
    if (-not (Test-Path -LiteralPath $dotnet)) {
        throw "The .NET 10 SDK is missing. It has to be in $(Split-Path $dotnet -Parent)."
    }
    $isUsed = (Test-Path -LiteralPath $Target) -and (Get-ChildItem -LiteralPath $Target -Force | Select-Object -First 1)
    if ($isUsed -and -not (Test-Path -LiteralPath (Join-Path $Target 'Patchbay.exe'))) {
        throw "$Target contains something else. It would be deleted, so choose an empty or new folder."
    }
    if ([bool] $Registry -ne [bool] $RegistryKey) {
        throw 'A registry needs both its address (-Registry) and its public key (-RegistryKey).'
    }
    if ($Bindings) { $Bindings = (Resolve-Path -LiteralPath $Bindings).ProviderPath }
    $runtime = Get-ChildItem -LiteralPath (Join-Path $root '.dotnet\shared\Microsoft.NETCore.App') -Directory |
        Sort-Object { [version] ($_.Name -replace '-.*') } | Select-Object -Last 1
    if (-not $runtime) { throw 'The .NET SDK in .dotnet contains no runtime.' }

    # Both programs contain the address and the key. An empty value would count as one.
    $env:PATCHBAY_REGISTRY = if ($Registry) { $Registry } else { $null }
    $env:PATCHBAY_REGISTRY_KEY = if ($RegistryKey) { $RegistryKey } else { $null }
    # This would replace the flags in .cargo\config.toml, which link the C runtime statically.
    $env:RUSTFLAGS = $null
    # Error messages contain the paths of all sources, and with them the name of your account. The
    # first is for Rust, the second for the parts in C.
    $short = "target.x86_64-pc-windows-msvc.rustflags=['--remap-path-prefix=$env:USERPROFILE=~']"
    $env:CFLAGS = "'/d1trimfile:$env:USERPROFILE\'"
    $env:CC_SHELL_ESCAPED_FLAGS = '1'
    $env:DOTNET_NOLOGO = '1'
    $env:DOTNET_CLI_TELEMETRY_OPTOUT = '1'
    $env:DOTNET_GENERATE_ASPNET_CERTIFICATE = 'false'

    $output = Get-Output
    $managed = [IO.Path]::GetFullPath((Join-Path $output 'package'))
    $release = Join-Path $output 'release'
    if (Test-Path -LiteralPath $new) { Remove-Item -LiteralPath $new -Recurse -Force }
    $components = Join-Path $new 'components'

    Start-Step 'Compiling the launcher and the loader'
    Build-Crates 'patchbay-bootstrap', 'patchbay-loader', 'patchbay-launcher'
    Copy-To (Join-Path $release 'patchbay-launcher.exe') (Join-Path $new 'Patchbay.exe')
    foreach ($name in 'version.dll', 'patchbay_loader.dll') {
        Copy-To (Join-Path $release $name) (Join-Path $components $name)
    }
    Copy-To (Join-Path $PSScriptRoot 'package-readme.txt') (Join-Path $new 'README.txt')

    Start-Step 'Compiling the runtime and the mod API'
    $folder = Build-Project 'managed\Patchbay.Runtime\Patchbay.Runtime.csproj'
    foreach ($name in 'Patchbay.Runtime.dll', 'Patchbay.dll') {
        Copy-To (Join-Path $folder $name) (Join-Path $components $name)
    }
    if (-not $Bindings) { $Bindings = Build-Bindings }
    $folder = Build-Project 'managed\Patchbay.Game\Patchbay.Game.csproj' "-p:StageTour=$Bindings"
    Copy-To (Join-Path $folder 'Patchbay.Game.dll') (Join-Path $components 'Patchbay.Game.dll')

    Start-Step "Adding .NET $($runtime.Name)"
    Copy-Item -LiteralPath $runtime.FullName (Join-Path $components 'dotnet') -Recurse
    foreach ($name in 'LICENSE.txt', 'ThirdPartyNotices.txt') {
        Copy-To (Join-Path $root ".dotnet\$name") (Join-Path $components "dotnet\$name")
    }

    # Players do not need these two, so the rest is worth having without them.
    $missing = @()
    Start-Step 'Compiling the files for authors'
    try {
        $folder = Build-Project 'sdk\Patchbay.Sdk.Generator\Patchbay.Sdk.Generator.csproj'
        Copy-To (Join-Path $folder 'Patchbay.Sdk.Generator.dll') (Join-Path $new 'sdk\Patchbay.Sdk.Generator.dll')
        foreach ($name in 'Patchbay.Sdk.props', 'Patchbay.Sdk.targets') {
            Copy-To (Join-Path $root "sdk\$name") (Join-Path $new "sdk\$name")
        }
        Move-Item -LiteralPath (Join-Path $new 'sdk') (Join-Path $components 'sdk')
    } catch {
        $missing += "components\sdk: $_"
        Remove-Item -LiteralPath (Join-Path $new 'sdk') -Recurse -Force -ErrorAction SilentlyContinue
    }
    if (-not $NoCli) {
        Start-Step 'Compiling the command line program'
        try {
            Build-Crates 'patchbay-cli'
            Copy-To (Join-Path $release 'patchbay.exe') (Join-Path $new 'tools\patchbay.exe')
        } catch {
            $missing += "tools\patchbay.exe: $_"
        }
    }

    Start-Step 'Collecting the licenses'
    $programs = 'patchbay-launcher', 'patchbay-loader', 'patchbay-bootstrap', 'patchbay-cli'
    $notices = & (Join-Path $PSScriptRoot 'notices.ps1') -Programs $programs
    [IO.File]::WriteAllText((Join-Path $new 'THIRD-PARTY.txt'), $notices)

    Start-Step 'Checking the package'
    $files = Get-ChildItem -LiteralPath $new -Recurse -File
    # The full bindings must not get in under another name either, whichever were used.
    $hashes = $Bindings, (Join-Path $root '.dev\StageTour.dll') | Where-Object { Test-Path -LiteralPath $_ } |
        ForEach-Object { (Get-FileHash -LiteralPath $_).Hash }
    $ofGame = 'StageTour*', '*.pbapi', 'GameAssembly.dll', 'UnityPlayer.dll', 'baselib.dll', 'global-metadata.dat'
    foreach ($file in $files) {
        $isNamed = $ofGame | Where-Object { $file.Name -like $_ }
        if ($isNamed -or (Get-FileHash -LiteralPath $file.FullName).Hash -in $hashes) {
            throw "$($file.FullName) is part of the game or was made from it. It must not be given to others."
        }
        if ($file.Extension -notin '.exe', '.dll') { continue }
        $bytes = [IO.File]::ReadAllBytes($file.FullName)
        if (Test-Account $bytes) { throw "$($file.FullName) contains the path of your user folder." }
        $runtimes = Get-Imports $bytes | Where-Object { $_ -match '^(vcruntime|msvcp|concrt)' }
        if ($runtimes) {
            throw "$($file.FullName) needs $($runtimes -join ', '), which many computers do not have."
        }
    }

    if (Test-Path -LiteralPath $Target) {
        # Deleting would stop half-way at a program that runs, and Windows lets nobody write to one.
        foreach ($program in Get-ChildItem -LiteralPath $Target -Recurse -File -Filter *.exe) {
            try { $program.Open('Open', 'ReadWrite').Close() } catch {
                throw "$($program.FullName) cannot be replaced. Close Patchbay and try again."
            }
        }
        Remove-Item -LiteralPath $Target -Recurse -Force
    }
    Move-Item -LiteralPath $new $Target
    $size = ($files | Measure-Object Length -Sum).Sum / 1MB
    Write-Host ("`n{0}: {1} files, {2:n0} MB" -f $Target, $files.Count, $size) -ForegroundColor Green
    if (-not $Registry) { Write-Host 'It knows no registry. Players have to enter one in the settings.' }
    foreach ($part in $missing) { Write-Warning "Left out: $part" }
} catch {
    Write-Host "`nThere is no new package: $_" -ForegroundColor Red
    exit 1
} finally {
    Pop-Location
    foreach ($name in $variables) { [Environment]::SetEnvironmentVariable($name, $before[$name]) }
}
