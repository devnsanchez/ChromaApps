#requires -Version 7.0
# Modèle embarqué dans Chroma. Ne jamais appeler le générateur du MSI personnel ici.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Bin,
    [string]$Wix
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (!$IsWindows) { throw 'La création du modèle ASUS nécessite Windows.' }
$Bin = (Resolve-Path -LiteralPath $Bin).Path
$exe = Get-Item -LiteralPath (Join-Path $Bin 'ChromaAura.exe')
if (!$exe.Length -or $exe.Attributes.HasFlag([IO.FileAttributes]::ReparsePoint)) {
    throw 'ChromaAura.exe doit être un fichier local non vide.'
}

# Vérifier aussi les ressources UTF-16 du binaire avant compression dans le cabinet.
function Assert-NeutralPayload([string]$Path) {
    $text = [Text.Encoding]::UTF8.GetString([IO.File]::ReadAllBytes($Path)).Replace([string][char]0, '').Replace('\', '/')
    if ($text -match '[A-Za-z]:/+(?:Users|Documents and Settings)/' -or
        ($env:USERPROFILE -and $text -match [regex]::Escape($env:USERPROFILE.Replace('\', '/').TrimEnd('/') + '/')) -or
        $text -match 'S-1-(?:5-21|12-1)-(?:[0-9]+-){3}[0-9]+') {
        throw 'Données personnelles dans le relais ASUS. Recompiler avec les préfixes de chemins remappés.'
    }
}
Assert-NeutralPayload $exe.FullName

if (!$Wix) {
    $local = Join-Path $PSScriptRoot '..\..\RustApps\target\wix\tools\net6.0\any\wix.dll'
    if (Test-Path -LiteralPath $local -PathType Leaf) {
        $Wix = $local
    } else {
        $command = Get-Command wix.exe -CommandType Application -ErrorAction SilentlyContinue
        if (!$command) { throw 'WiX 5 introuvable. Préciser le chemin de wix.dll ou wix.exe avec -Wix.' }
        $Wix = $command.Source
    }
}
$Wix = (Resolve-Path -LiteralPath $Wix).Path
$out = [IO.Directory]::CreateDirectory((Join-Path $Bin 'aura-template')).FullName
$msi = Join-Path $out 'ChromaAura.template.msi'
$options = @('build', (Join-Path $PSScriptRoot 'ChromaAura.wxs'), '-arch', 'x64', '-d', "Dist=$Bin",
             '-intermediatefolder', (Join-Path $out 'obj'), '-pdbtype', 'none', '-o', $msi)
$previous = $env:CHROMA_AURA_OWNER_SID
try {
    # Le SID nul ne désigne aucun compte. La condition de lancement et les trois
    # ACL restent verrouillées jusqu'à la personnalisation explicite dans Chroma.
    $env:CHROMA_AURA_OWNER_SID = 'S-1-0-0'
    if ([IO.Path]::GetExtension($Wix) -eq '.dll') {
        $result = & dotnet $Wix @options 2>&1
    } else {
        $result = & $Wix @options 2>&1
    }
    if ($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath $msi -PathType Leaf)) {
        throw ("Échec de WiX. " + ($result -join [Environment]::NewLine))
    }
} finally {
    $env:CHROMA_AURA_OWNER_SID = $previous
}
Assert-NeutralPayload $msi
$msi
