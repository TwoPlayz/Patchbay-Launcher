<#
.SYNOPSIS
Gives the licenses of all Rust libraries that are inside of our programs and those of .NET, as one text.

.DESCRIPTION
Rust puts the code of its libraries into our files, and their licenses ask to be passed on with it.

.PARAMETER DotNet
The folder with the .NET we give away. Its licenses are next to it.
#>
param([Parameter(Mandatory)] [string[]] $Programs, [Parameter(Mandatory)] [string] $DotNet)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2
$root = Split-Path $PSScriptRoot -Parent
Push-Location -LiteralPath $root
try {
    $text = cargo metadata --offline --format-version 1 --filter-platform x86_64-pc-windows-msvc
    if ($LASTEXITCODE) { throw 'cargo metadata failed.' }
} finally { Pop-Location }
$all = $text | ConvertFrom-Json
$nodes = @{}
foreach ($node in $all.resolve.nodes) { $nodes[$node.id] = $node }
$packages = @{}
foreach ($entry in $all.packages) { $packages[$entry.id] = $entry }

$found = @{}
$open = New-Object Collections.Generic.Stack[string]
foreach ($entry in $all.packages) { if ($entry.name -in $Programs) { $open.Push($entry.id) } }
if ($open.Count -ne $Programs.Count) { throw 'A program is missing.' }
while ($open.Count) {
    $id = $open.Pop()
    if ($found.ContainsKey($id)) { continue }
    $found[$id] = $packages[$id]
    foreach ($dependency in $nodes[$id].deps) {
        # Those for tests and build scripts are not in the program.
        if ($dependency.dep_kinds | Where-Object { -not $_.kind }) { $open.Push($dependency.pkg) }
    }
}

# Many share one text.
$texts = [ordered] @{}
foreach ($name in 'LICENSE.txt', 'ThirdPartyNotices.txt') {
    $license = [IO.File]::ReadAllText((Join-Path $DotNet $name)).Replace("`r", '').Trim()
    $texts[$license] = @(".NET, $name")
}
foreach ($entry in $found.Values | Where-Object { $_.source } | Sort-Object name, version) {
    $folder = Split-Path $entry.manifest_path -Parent
    $files = Get-ChildItem -LiteralPath $folder -File |
        Where-Object { $_.Name -match '^(LICEN[CS]E|COPYING|COPYRIGHT|NOTICE|UNLICENSE)' }
    # The fonts of egui have licenses of their own.
    $fonts = Join-Path $folder 'fonts'
    if (Test-Path -LiteralPath $fonts) { $files = @($files) + @(Get-ChildItem -LiteralPath $fonts -File -Filter *.txt) }
    $license = if ($files) {
        ($files | ForEach-Object { [IO.File]::ReadAllText($_.FullName).Replace("`r", '').Trim() }) -join "`n`n"
    } else {
        "License: $($entry.license). The package contains no text of it. $($entry.repository)"
    }
    if (-not $texts.Contains($license)) { $texts[$license] = @() }
    $texts[$license] += "$($entry.name) $($entry.version) ($($entry.license))"
}
$line = '=' * 78
$parts = foreach ($license in $texts.Keys) { "$line`n$($texts[$license] -join "`n")`n$line`n`n$license`n" }
"Patchbay contains .NET and the following libraries. These are their licenses.`n`n" +
    ($parts -join "`n")
