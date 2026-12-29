#requires -Version 7.0
# Les fichiers à distribuer sont énumérés dans le manifeste WiX.
[CmdletBinding()]
param(
    [string]$Dist = (Join-Path $PSScriptRoot '..\update-out'),
    [string]$Output = (Join-Path $PSScriptRoot '..'),
    [string]$Wix,
    [string]$Archive
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$Dist = (Resolve-Path -LiteralPath $Dist).Path
$version = (Select-String -Path "$root\Cargo.toml" -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
if ($version -notmatch '^\d{1,3}\.\d{1,3}\.\d{1,5}$') { throw 'Version MSI invalide.' }
$null = [IO.Directory]::CreateDirectory($Output)
$msi = Join-Path $Output "RustPilot-chroma-$version-windows-x64.msi"
& (Join-Path $root 'scripts\Assert-CleanPayload.ps1') -Dist $Dist
if (!$Wix) {
    $Wix = & (Join-Path $PSScriptRoot 'Get-Wix.ps1')
}
& dotnet $Wix build "$root\scripts\Chroma.wxs" -arch x64 -d "Version=$version" -d "Root=$root" -d "Dist=$Dist" -pdbtype none -o $msi
if ($LASTEXITCODE -or !(Test-Path -LiteralPath $msi)) { throw 'Échec de création du MSI.' }
& (Join-Path $root 'scripts\Assert-Installer.ps1') -Installer $msi -Dist $Dist -Version $version -Wix $Wix
Get-FileHash -LiteralPath $msi
