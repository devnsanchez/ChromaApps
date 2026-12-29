[CmdletBinding()]
param(
    [ValidatePattern('^\d{1,3}\.\d{1,3}\.\d{1,5}$')]
    [string]$Version = '0.3.9',
    [string]$Dist = (Join-Path $PSScriptRoot '..\dist'),
    [string]$Wix = (Join-Path $PSScriptRoot '..\..\RustApps\target\wix\tools\net6.0\any\wix.dll')
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$Dist = (Resolve-Path -LiteralPath $Dist).Path
& (Join-Path $PSScriptRoot 'Assert-CleanPayload.ps1') -Dist $Dist
$msi = Join-Path $Dist "RustCoreChroma-$Version-x64.msi"
$options = @('build', (Join-Path $PSScriptRoot 'Chroma.wxs'), '-arch', 'x64',
             '-d', "Version=$Version", '-d', "Root=$root", '-d', "Dist=$Dist",
             '-pdbtype', 'none', '-o', $msi)
if (Test-Path -LiteralPath $Wix -PathType Leaf) {
    & dotnet $Wix @options
} elseif (Get-Command wix.exe -ErrorAction SilentlyContinue) {
    $Wix = (Get-Command wix.exe -CommandType Application).Source
    & $Wix @options
} else {
    throw 'WiX Toolset 5 introuvable. Indiquer le chemin de wix.dll avec -Wix.'
}
if ($LASTEXITCODE -ne 0) { throw "Echec de WiX ($LASTEXITCODE)" }
& (Join-Path $PSScriptRoot 'Assert-Installer.ps1') -Installer $msi -Dist $Dist -Version $Version -Wix $Wix
$hash = (Get-FileHash -LiteralPath $msi -Algorithm SHA256).Hash.ToLowerInvariant()
"$hash  $([IO.Path]::GetFileName($msi))" | Set-Content -LiteralPath "$msi.sha256" -Encoding ascii
[PSCustomObject]@{Installer=$msi; SHA256=$hash; Bytes=(Get-Item -LiteralPath $msi).Length}
