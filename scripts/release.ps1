<#
.SYNOPSIS
Makes Patchbay.zip for players, and publishes it as a release on GitHub if you ask for it.

.DESCRIPTION
The version is the one in Cargo.toml, and docs\releases\<version>.md says what is new. The website and the
links in the guides always lead to the newest release, so the file keeps its name.

A new version:
  1. raise the version in Cargo.toml and write docs\releases\<version>.md
  2. scripts\release.ps1              builds .dev\package and .dev\release\Patchbay.zip. Try it.
  3. commit and push
  4. scripts\release.ps1 -Publish     puts the zip file you tried online

.PARAMETER Publish
Publishes the zip file from the last run. It builds nothing.
#>
param([switch] $Publish)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2

$repository = 'TwoPlayz/StageTourMod'
$registry = 'https://twoplayz.github.io/patchbay-mods/v1/'
# Public. The secret half signs the list of mods and is not in any repository.
$registryKey = '97b4c601de42187b621f8060559af5e8af5ffd0165d8975e7636d9805a9945ea'

$root = Split-Path $PSScriptRoot -Parent
$package = Join-Path $root '.dev\package'
$zipFile = Join-Path $root '.dev\release\Patchbay.zip'
$version = [regex]::Match([IO.File]::ReadAllText((Join-Path $root 'Cargo.toml')), '(?m)^version = "(.+)"').Groups[1].Value
$notes = Join-Path $root "docs\releases\$version.md"
if (-not (Test-Path -LiteralPath $notes)) { throw "$notes is missing. It says what is new." }

if ($Publish) {
    if (-not (Test-Path -LiteralPath $zipFile)) { throw 'There is no zip file yet. Run this without -Publish first.' }
    Push-Location -LiteralPath $root
    try {
        if (git status --porcelain) { throw 'Commit your changes first.' }
        git fetch --quiet origin
        if ((git rev-parse HEAD) -ne (git rev-parse origin/main)) { throw 'Push main first.' }
        gh release create "v$version" $zipFile --repo $repository --target main --title "Patchbay $version" --notes-file $notes
        if ($LASTEXITCODE) { throw 'GitHub did not accept the release.' }
    } finally { Pop-Location }
    return
}

& (Join-Path $PSScriptRoot 'package.ps1') -Target $package -Registry $registry -RegistryKey $registryKey
if ($LASTEXITCODE) { throw 'There is no package.' }
New-Item -ItemType Directory -Force (Split-Path $zipFile -Parent) | Out-Null
if (Test-Path -LiteralPath $zipFile) { Remove-Item -LiteralPath $zipFile }
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
$zip = [IO.Compression.ZipFile]::Open($zipFile, 'Create')
try {
    foreach ($file in Get-ChildItem -LiteralPath $package -Recurse -File) {
        $name = $file.FullName.Substring($package.Length + 1).Replace('\', '/')
        [void] [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $file.FullName, $name, 'Optimal')
    }
} finally { $zip.Dispose() }
"{0}: Patchbay {1}, {2:n0} MB`nsha256 {3}" -f $zipFile, $version, ((Get-Item -LiteralPath $zipFile).Length / 1MB),
    (Get-FileHash -LiteralPath $zipFile).Hash.ToLowerInvariant()
