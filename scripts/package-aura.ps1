#requires -Version 7.0
# Paquet local lié à un seul SID Windows. Ne jamais le publier ou le joindre au MSI principal.
[CmdletBinding()]
param(
    [string]$Dist = (Join-Path $PSScriptRoot '..\target\distrib\release'),
    [string]$Wix = (Join-Path $PSScriptRoot '..\..\RustApps\target\wix\tools\net6.0\any\wix.dll')
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (!$IsWindows -or $env:CI -or $env:GITHUB_ACTIONS -or $env:TF_BUILD) {
    throw 'Création réservée au compte Windows local qui utilisera le relais ASUS.'
}
$sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
if ($sid -notmatch '^S-1-5-21-(?:[0-9]+-){3}[0-9]+$') {
    throw 'Un compte Windows individuel est requis pour ce paquet personnel.'
}
$Dist = (Resolve-Path -LiteralPath $Dist).Path
$exe = Get-Item -LiteralPath (Join-Path $Dist 'ChromaAura.exe')
if (!$exe.Length -or $exe.Attributes.HasFlag([IO.FileAttributes]::ReparsePoint)) {
    throw 'Le fichier ChromaAura.exe doit être un exécutable local non vide.'
}
# Examiner l'entrée avant la compression du cabinet MSI, y compris les ressources UTF-16.
$bytes = [IO.File]::ReadAllBytes($exe.FullName)
$text = [Text.Encoding]::UTF8.GetString($bytes).Replace([string][char]0, '').Replace('\', '/')
if ($text -match '[A-Za-z]:/+(?:Users|Documents and Settings)/' -or
    $text -match [regex]::Escape($env:USERPROFILE.Replace('\', '/').TrimEnd('/') + '/') -or
    $text.Contains($sid)) {
    throw 'Données personnelles dans ChromaAura.exe. Recompiler avec les préfixes de chemins remappés.'
}
$manifest = Join-Path $PSScriptRoot 'ChromaAura.wxs'
$version = ([xml](Get-Content -LiteralPath $manifest -Raw)).Wix.Package.Version
$out = Join-Path $PSScriptRoot '..\target\acces-asus-personnel'
$null = [IO.Directory]::CreateDirectory($out)
$out = (Resolve-Path -LiteralPath $out).Path
$msi = Join-Path $out "RustCoreChroma-AccesASUS-$version-x64.msi"
$options = @('build', $manifest, '-arch', 'x64', '-d', "Dist=$Dist",
             '-intermediatefolder', (Join-Path $out 'obj'), '-pdbtype', 'none', '-o', $msi)
$previous = $env:CHROMA_AURA_OWNER_SID
try {
    # Garder le SID hors des arguments de la commande et des diagnostics.
    $env:CHROMA_AURA_OWNER_SID = $sid
    if (Test-Path -LiteralPath $Wix -PathType Leaf) {
        $result = & dotnet $Wix @options 2>&1
    } elseif (Get-Command wix.exe -ErrorAction SilentlyContinue) {
        $result = & wix.exe @options 2>&1
    } else {
        throw 'WiX Toolset 5 introuvable. Indiquer le chemin de wix.dll avec -Wix.'
    }
    if ($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath $msi -PathType Leaf)) {
        throw ("Échec de WiX. " + ($result -join "`n").Replace($sid, '[compte local]'))
    }
} finally {
    $env:CHROMA_AURA_OWNER_SID = $previous
}
$hash = (Get-FileHash -LiteralPath $msi -Algorithm SHA256).Hash.ToLowerInvariant()
"$hash  $([IO.Path]::GetFileName($msi))" | Set-Content -LiteralPath "$msi.sha256" -Encoding ascii
Write-Warning 'Ce MSI contient le SID du compte Windows. Ne pas le publier.'
[PSCustomObject]@{Installer=$msi; SHA256=$hash; Bytes=(Get-Item -LiteralPath $msi).Length}
