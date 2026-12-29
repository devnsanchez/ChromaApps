#requires -Version 7.0
# Lire et extraire avec WiX. Aucune action du MSI n'est exécutée.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Installer,
    [Parameter(Mandatory)][string]$Dist,
    [Parameter(Mandatory)][string]$Version,
    [Parameter(Mandatory)][string]$Wix
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$expected = @{
    DesktopExe       = @('RustCoreChroma.exe', $Dist, 'RustCoreChroma.exe', 'Desktop')
    CliExe           = @('chroma-cli.exe', $Dist, 'chroma-cli.exe', 'CommandLine')
    ChromaLicense    = @('LICENCE-APPLICATION.txt', $root, 'LICENSE', 'ApplicationLicense')
    ChromaNotice     = @('NOTICE-CHROMA.txt', $root, 'scripts\NOTICE-CHROMA.txt', 'ApplicationLicense')
    LucideLicense    = @('LICENSE-Lucide.txt', $root, 'docs\LICENSE-Lucide.txt', 'Attribution')
    AsusDisplaySetup = @('prepare-display-control.ps1', $root, 'scripts\prepare-display-control.ps1', 'DisplayControlSetup')
}
# Garder les preuves de chaque fabrication dans target, jamais dans le paquet.
$check = Join-Path $root ('target\chroma-check-' + [guid]::NewGuid().ToString('N'))
$null = New-Item -Path $check -ItemType Directory
$out = Join-Path $check 'extrait'
$manifest = Join-Path $check 'paquet.wxs'
$options = @('msi', 'decompile', $Installer, '-x', $out, '-out', $manifest)
if ([IO.Path]::GetExtension($Wix) -eq '.dll') {
    & dotnet $Wix @options
} else {
    & $Wix @options
}
if ($LASTEXITCODE) { throw 'Extraction de contrôle impossible.' }
[xml]$xml = Get-Content -LiteralPath $manifest -Raw -Encoding utf8
$package = $xml.Wix.Package
if ($package.Version -cne $Version -or $package.Scope -cne 'perUser' -or
    $package.UpgradeCode -ne '{4014704B-0101-4E68-A283-F7B91861CDC1}') {
    throw 'Identité ou portée MSI incorrecte.'
}
$files = $xml.GetElementsByTagName('File')
$payload = @(Get-ChildItem -LiteralPath (Join-Path $out 'File') -Recurse -File -Force)
if ($files.Count -ne $expected.Count -or $payload.Count -ne $expected.Count) {
    throw 'Liste des fichiers du MSI incomplète ou inattendue.'
}
$components = @($package.Feature.ComponentRef | ForEach-Object { $_.Id })
foreach ($file in $files) {
    $id = $file.Id
    $component = $file.ParentNode
    $entry = $expected[$id]
    if (!$entry -or $file.GetAttribute('Name') -cne $entry[0] -or
        $component.Id -cne $entry[3] -or $component.Id -cnotin $components -or
        $component.ParentNode.Id -cne 'INSTALLFOLDER' -or $component.GetAttribute('Permanent') -eq 'yes') {
        throw "Fichier ou composant MSI incorrect pour $id."
    }
    $source = Join-Path $entry[1] $entry[2]
    $actual = Join-Path $out "File\$id"
    if ((Get-FileHash -LiteralPath $source).Hash -cne (Get-FileHash -LiteralPath $actual).Hash) {
        throw "Contenu différent dans le MSI pour $id."
    }
    $expected.Remove($id)
}
if ($expected.Count) { throw 'Fichiers absents du MSI.' }
$license = $xml.GetElementsByTagName('Component') | Where-Object Id -CEQ 'ApplicationLicense'
$registry = $license.RegistryValue
if ($registry.Root -cne 'HKCU' -or $registry.Key -cne 'Software\RustCore\Chroma\Installer' -or
    $registry.GetAttribute('Name') -cne 'ApplicationLicense' -or $registry.Value -cne '[#ChromaLicense]' -or
    $registry.KeyPath -cne 'yes' -or $license.Guid -ne '{9D915831-8717-46EA-941E-9697BCEC916F}') {
    throw 'La licence doit suivre la désinstallation normale du composant utilisateur.'
}
$remove = @($xml.GetElementsByTagName('RemoveFolder') | Where-Object {
    $_.Directory -ceq 'INSTALLFOLDER' -and $_.On -ceq 'uninstall'
})
if ($remove.Count -ne 1 -or $xml.GetElementsByTagName('RemoveFile').Count -ne 0) {
    throw 'Nettoyage du dossier incorrect ou suppression non ciblée.'
}
if ((Get-FileHash -LiteralPath (Join-Path $out 'Icon\ChromaIcon')).Hash -cne
    (Get-FileHash -LiteralPath (Join-Path $root 'assets\Chroma.ico')).Hash) {
    throw 'Icône MSI différente de la source.'
}
