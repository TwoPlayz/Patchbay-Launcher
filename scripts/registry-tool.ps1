<#
.SYNOPSIS
Makes the zip file with which the workflows of a registry check mods.

.DESCRIPTION
It contains the command line program, the files it compares mods with, and the licenses of what is in them.
Upload it as a release and write its address and hash into .github\patchbay-release.json of the registry.

.PARAMETER Package
A complete package from scripts\package.ps1, by default dist\Patchbay.

.PARAMETER Target
The zip file. It must not exist yet, because a published file never changes.
#>
param(
    [string] $Package,
    [Parameter(Mandatory)] [string] $Target
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2

$root = Split-Path $PSScriptRoot -Parent
if (-not $Package) { $Package = Join-Path $root 'dist\Patchbay' }
$Target = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Target)
if (Test-Path -LiteralPath $Target) { throw "$Target exists already." }

$work = Join-Path ([IO.Path]::GetTempPath()) "patchbay-$([guid]::NewGuid())"
try {
    New-Item -ItemType Directory $work | Out-Null
    Copy-Item -LiteralPath (Join-Path $Package 'tools\patchbay.exe') $work
    Copy-Item -LiteralPath (Join-Path $Package 'components') $work -Recurse
    # Only for projects of mods. The list says that they are there, so it goes too.
    foreach ($name in 'sdk', 'contents.json') {
        $part = Join-Path $work "components\$name"
        if (Test-Path -LiteralPath $part) { Remove-Item -LiteralPath $part -Recurse -Force }
    }
    # Where people look for it.
    Move-Item -LiteralPath (Join-Path $work 'components\THIRD-PARTY.txt') $work
    New-Item -ItemType Directory -Force (Split-Path $Target -Parent) | Out-Null
    Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
    $zip = [IO.Compression.ZipFile]::Open($Target, 'Create')
    try {
        # CreateFromDirectory writes names with backslashes here, which other programs do not understand.
        foreach ($file in Get-ChildItem -LiteralPath $work -Recurse -File) {
            $name = $file.FullName.Substring($work.Length + 1).Replace('\', '/')
            [void] [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $file.FullName, $name, 'Optimal')
        }
    } finally { $zip.Dispose() }
} finally {
    if (Test-Path -LiteralPath $work) { Remove-Item -LiteralPath $work -Recurse -Force }
}
"{0}: {1:n0} MB`nsha256 {2}" -f $Target, ((Get-Item -LiteralPath $Target).Length / 1MB),
    (Get-FileHash -LiteralPath $Target).Hash.ToLowerInvariant()
