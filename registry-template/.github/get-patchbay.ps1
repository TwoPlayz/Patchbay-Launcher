# Downloads the Patchbay release named in patchbay-release.json and unpacks it to $Folder. The hash
# makes sure that it is still the program the maintainers chose.
param([Parameter(Mandatory)][string]$Folder)
$ErrorActionPreference = 'Stop'

$release = Get-Content "$PSScriptRoot/patchbay-release.json" -Raw | ConvertFrom-Json
if (-not $release.url -or -not $release.sha256) {
    throw 'Write the address and the SHA-256 hash of a Patchbay release into .github/patchbay-release.json.'
}
$archive = Join-Path ([IO.Path]::GetTempPath()) 'patchbay.zip'
Invoke-WebRequest -Uri $release.url -OutFile $archive
$actual = (Get-FileHash $archive -Algorithm SHA256).Hash
if ($actual -ne $release.sha256) {
    throw "The release has the hash $actual instead of $($release.sha256)."
}
Expand-Archive $archive -DestinationPath $Folder
