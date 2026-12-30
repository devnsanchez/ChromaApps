#requires -Version 7.0
# Point d'entrée historique, même installateur que la distribution GitHub.
[CmdletBinding()]
param(
    [string]$Version,
    [string]$Dist = (Join-Path $PSScriptRoot '..\dist'),
    [string]$Wix
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$current = (Select-String -Path "$root\Cargo.toml" -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
if ($Version -and $Version -cne $current) { throw 'Version différente du manifeste Chroma.' }
& "$root\tools\Build-Installer.ps1" -Wix $Wix -Dist $Dist -Output $Dist | Out-Host
$exe = Join-Path $Dist "RustPilot-chroma-$current-windows-x64-setup.exe"
$hash = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash.ToLowerInvariant()
"$hash  $([IO.Path]::GetFileName($exe))" | Set-Content -LiteralPath "$exe.sha256" -Encoding ascii
[PSCustomObject]@{Installer=$exe; SHA256=$hash; Bytes=(Get-Item -LiteralPath $exe).Length}
