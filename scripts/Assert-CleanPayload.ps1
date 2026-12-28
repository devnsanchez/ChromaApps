[CmdletBinding()]
param([Parameter(Mandatory)][string]$Dist)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path

# Examiner les entrées de Chroma.wxs avant compression. Une recherche dans le
# MSI final ne voit pas les chemins Rust stockés dans le cabinet compressé.
$files = @(
    (Join-Path $Dist 'RustCoreChroma.exe')
    (Join-Path $Dist 'chroma-cli.exe')
    (Join-Path $root 'assets\Chroma.ico')
    (Join-Path $root 'docs\LICENSE-Lucide.txt')
    (Join-Path $root 'scripts\prepare-display-control.ps1')
)
$profilePattern = '[A-Za-z]:/+(?:Users|Documents and Settings)/'
if ($env:USERPROFILE) {
    $profilePattern += '|' + [regex]::Escape($env:USERPROFILE.Replace('\', '/').TrimEnd('/') + '/')
}
foreach ($file in $files) {
    $item = Get-Item -LiteralPath $file
    if (!$item.Length) { throw "Fichier vide ou invalide : $($item.Name)" }
    # Les préfixes ASCII se retrouvent aussi en UTF-16 dans les ressources PE.
    $text = [Text.Encoding]::UTF8.GetString([IO.File]::ReadAllBytes($item.FullName)).Replace([string][char]0, '').Replace('\', '/')
    if ($text -match $profilePattern) {
        throw "Chemin de profil Windows dans $($item.Name). Recompiler avec tools/Build-Update.ps1 avant de créer le MSI."
    }
}
