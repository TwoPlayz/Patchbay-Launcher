<#
.SYNOPSIS
Writes down again what Patchbay.Game and the example mods use of the game, in managed\StageTour.txt.

.DESCRIPTION
Computers without the game, such as those of GitHub, compile these with a StageTour.dll made from this text.
Run this if they cannot compile them any more, because something new is used, and after an update of the
game. Then commit the text.

It compiles everything twice, with the full bindings and with the new text, and the DLLs have to be the
same byte for byte.

.PARAMETER Bindings
StageTour.dll of the installed game, by default .dev\StageTour.dll. README.md says how to make it.
#>
param([string] $Bindings)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2

$root = Split-Path $PSScriptRoot -Parent
$game = Join-Path $root 'managed\Patchbay.Game'
$examples = Join-Path $root 'examples'
$text = Join-Path $root 'managed\StageTour.txt'
if (-not $Bindings) { $Bindings = Join-Path $root '.dev\StageTour.dll' }
$Bindings = (Resolve-Path -LiteralPath $Bindings).ProviderPath

# Debug information would name the StageTour.dll, so there is none.
function Build-Project([string] $project, [string[]] $options) {
    & (Join-Path $root '.dotnet\dotnet.exe') build $project -c Release -p:DebugType=none @options | Out-Host
    if ($LASTEXITCODE) { throw "$project cannot be compiled. The reason is above." }
}

# Returns Patchbay.Game.dll and the DLLs of the example mods.
function Build-All([string] $name, [string] $stageTour) {
    $folder = Join-Path $work $name
    Build-Project $game '--artifacts-path', $folder, "-p:StageTour=$stageTour"
    $built = Join-Path $folder 'bin\Patchbay.Game\release'
    Join-Path $built 'Patchbay.Game.dll'

    # The project of a mod looks for the API one folder above the SDK.
    $sdk = Join-Path $built 'sdk'
    New-Item -ItemType Directory $sdk | Out-Null
    Copy-Item (Join-Path $root 'sdk\Patchbay.Sdk.*') $sdk -Include *.props, *.targets
    Copy-Item -LiteralPath (Join-Path $work 'bin\Patchbay.Sdk.Generator\release\Patchbay.Sdk.Generator.dll') $sdk
    foreach ($example in Get-ChildItem -LiteralPath $examples -Directory) {
        # The compiler writes next to the project, so it gets a copy.
        $copy = Join-Path $folder $example.Name
        New-Item -ItemType Directory $copy | Out-Null
        Get-ChildItem -LiteralPath $example.FullName -File | Copy-Item -Destination $copy
        [IO.File]::WriteAllText((Join-Path $copy 'Patchbay.Local.props'),
            '<Project><Import Project="$(PatchbaySdk)Patchbay.Sdk.props" /></Project>')
        Build-Project $copy '-p:PatchbayCheck=false', "-p:PatchbaySdk=$sdk/", "-p:PatchbayBindings=$stageTour"
        Join-Path $copy "bin\$($example.Name).dll"
    }
}

function Invoke-Reference([string[]] $options) {
    & cargo run -p patchbay-bindgen --example reference -- @options | Out-Host
    if ($LASTEXITCODE) { throw 'The reason is above.' }
}

$work = Join-Path ([IO.Path]::GetTempPath()) "patchbay-reference-$([Guid]::NewGuid().ToString('N'))"
New-Item -ItemType Directory $work | Out-Null
Push-Location -LiteralPath $root
try {
    Build-Project 'sdk\Patchbay.Sdk.Generator' '--artifacts-path', $work
    $wanted = Build-All 'full' $Bindings
    Invoke-Reference (@('describe', $Bindings, $text, $game, $examples) + $wanted)
    $reference = Join-Path $work 'StageTour.dll'
    Invoke-Reference 'build', $text, $reference
    $made = Build-All 'reference' $reference
    for ($i = 0; $i -lt $wanted.Count; $i++) {
        $name = Split-Path $wanted[$i] -Leaf
        if ((Get-FileHash -LiteralPath $made[$i]).Hash -ne (Get-FileHash -LiteralPath $wanted[$i]).Hash) {
            throw "$name is not the same with $text. Do not commit it."
        }
        Write-Host "$name is the same" -ForegroundColor Green
    }
} finally {
    Pop-Location
    Remove-Item -LiteralPath $work -Recurse -Force
}
