<#
.SYNOPSIS
Makes the two files of a release.

.DESCRIPTION
    .dev\release\Patchbay.exe       for players. Everything is inside of it
    .dev\release\Patchbay-Dev.zip   for people who make mods

The version is the one in Cargo.toml, and docs\releases\<version>.md says what is new. The website and the
links in the guides always lead to the newest release, so the files keep their names.

This publishes nothing. .dev\package has the same files unpacked.

.PARAMETER Bindings
StageTour.dll, see package.ps1.
#>
param([string] $Bindings)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2

$registry = 'https://twoplayz.github.io/patchbay-mods/v1/'
# Public. The secret half signs the list of mods and is not in any repository.
$registryKey = '97b4c601de42187b621f8060559af5e8af5ffd0165d8975e7636d9805a9945ea'

$root = Split-Path $PSScriptRoot -Parent
$package = Join-Path $root '.dev\package'
$release = Join-Path $root '.dev\release'
$version = [regex]::Match([IO.File]::ReadAllText((Join-Path $root 'Cargo.toml')), '(?m)^version = "(.+)"').Groups[1].Value
$notes = Join-Path $root "docs\releases\$version.md"
if (-not (Test-Path -LiteralPath $notes)) { throw "$notes is missing. It says what is new." }

& (Join-Path $PSScriptRoot 'package.ps1') -Target $package -Registry $registry -RegistryKey $registryKey -Bindings $Bindings
if ($LASTEXITCODE) { throw 'There is no package.' }
# The package is worth having without these, a release is not.
foreach ($part in 'tools\patchbay.exe', 'components\sdk', 'mods') {
    if (-not (Test-Path -LiteralPath (Join-Path $package $part))) { throw "$part is missing. The reason is above." }
}

New-Item -ItemType Directory -Force $release | Out-Null
$program = Join-Path $release 'Patchbay.exe'
$zipFile = Join-Path $release 'Patchbay-Dev.zip'
foreach ($old in $program, $zipFile) { if (Test-Path -LiteralPath $old) { Remove-Item -LiteralPath $old } }
Copy-Item -LiteralPath (Join-Path $package 'Patchbay.exe') $program
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
$zip = [IO.Compression.ZipFile]::Open($zipFile, 'Create')
try {
    foreach ($file in Get-ChildItem -LiteralPath $package -Recurse -File) {
        $name = $file.FullName.Substring($package.Length + 1).Replace('\', '/')
        if ($name -eq 'Patchbay.exe') { continue }
        [void] [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $file.FullName, $name, 'Optimal')
    }
} finally { $zip.Dispose() }
"Patchbay $version"
foreach ($file in Get-Item -LiteralPath $program, $zipFile) {
    "{0}: {1:n1} MB`nsha256 {2}" -f $file.FullName, ($file.Length / 1MB),
        (Get-FileHash -LiteralPath $file.FullName).Hash.ToLowerInvariant()
}
