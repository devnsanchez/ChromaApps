#requires -Version 7.0
# Trois sorties distinctes. Seul le paquet générique rejoint l’installateur.
[CmdletBinding(DefaultParameterSetName='Template')]
param(
    [Parameter(Mandatory)][string]$Bin,
    [string]$Wix,
    [Parameter(ParameterSetName='Personal')][switch]$Personal,
    [Parameter(Mandatory, ParameterSetName='Bundle')]
    [ValidatePattern('^\d{1,3}\.\d{1,3}\.\d{1,5}$')][string]$BundleVersion
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (!$IsWindows) { throw 'La création du lecteur de sondes nécessite Windows.' }
$Bin = (Resolve-Path -LiteralPath $Bin).Path
$exe = Get-Item -LiteralPath (Join-Path $Bin 'ChromaSensors.exe')
if ($exe.PSIsContainer -or !$exe.Length -or $exe.Attributes.HasFlag([IO.FileAttributes]::ReparsePoint)) {
    throw 'ChromaSensors.exe doit être un fichier local non vide.'
}

function Assert-SensorPayload([string]$Path) {
    # Les ressources PE peuvent contenir des chemins en UTF-16.
    $text = [Text.Encoding]::UTF8.GetString([IO.File]::ReadAllBytes($Path)).Replace([string][char]0, '').Replace('\', '/')
    if ($text -match '[A-Za-z]:/+(?:Users|Documents and Settings)/' -or
        ($env:USERPROFILE -and $text -match [regex]::Escape($env:USERPROFILE.Replace('\', '/').TrimEnd('/') + '/')) -or
        $text -match 'S-1-(?:5-21|12-1)-(?:[0-9]+-){3}[0-9]+') {
        throw 'Données personnelles détectées dans le composant des sondes. Recompiler avec les préfixes de chemins remappés.'
    }
}
Assert-SensorPayload $exe.FullName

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
function Invoke-SensorsWix([string[]]$Options) {
    if ([IO.Path]::GetExtension($Wix) -eq '.dll') {
        $result = & dotnet $Wix @Options 2>&1
    } else {
        $result = & $Wix @Options 2>&1
    }
    if ($LASTEXITCODE) { throw ('Échec de WiX. ' + ($result -join [Environment]::NewLine)) }
}

$sid = 'S-1-0-0'
$version = '1.0.0'
$defines = @()
$directory = 'sensors-template'
$name = 'ChromaSensors.template.msi'
if ($BundleVersion) {
    $version = $BundleVersion
    $directory = 'sensors-bundle'
    $name = 'ChromaSensors.msi'
    $defines = @('-d', "BundleVersion=$version")
} elseif ($Personal) {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    try {
        $sid = $identity.User.Value
    } finally { $identity.Dispose() }
    if ($sid -notmatch '^S-1-5-21-(?:[0-9]+-){3}[0-9]+$') {
        throw 'Un compte Windows individuel est requis.'
    }
    $directory = 'sensors-personal'
    $name = 'RustCoreChroma-SondesCPU-1.0.0-x64.msi'
}
$out = [IO.Directory]::CreateDirectory((Join-Path $Bin $directory)).FullName
$msi = Join-Path $out $name
$previous = $env:CHROMA_SENSORS_OWNER_SID
try {
    $env:CHROMA_SENSORS_OWNER_SID = $sid
    Invoke-SensorsWix -Options (@(
        'build', (Join-Path $PSScriptRoot 'ChromaSensors.wxs'), '-arch', 'x64', '-d', "Dist=$Bin",
        '-intermediatefolder', (Join-Path $out 'obj'), '-pdbtype', 'none', '-o', $msi
    ) + $defines)
} finally {
    $env:CHROMA_SENSORS_OWNER_SID = $previous
}
if (!(Test-Path -LiteralPath $msi -PathType Leaf)) { throw 'MSI des sondes absent.' }
if (!$Personal) { Assert-SensorPayload $msi }

# Vérifier le paquet réellement produit et la charge extraite, sans installation.
$manifest = Join-Path $out 'paquet.wxs'
$extract = Join-Path $out 'extrait'
Invoke-SensorsWix -Options @('msi', 'decompile', $msi, '-x', $extract, '-out', $manifest)
[xml]$xml = Get-Content -LiteralPath $manifest -Raw -Encoding utf8
$package = $xml.Wix.Package
$services = $xml.GetElementsByTagName('ServiceInstall')
$files = $xml.GetElementsByTagName('File')
if ($package.Version -cne $version -or $package.UpgradeCode -ne '{B5E21635-9EE8-4B3B-ACC8-37439964467B}' -or
    $services.Count -ne 1 -or $services[0].GetAttribute('Name') -cne 'RustCoreChromaSensors' -or
    $services[0].GetAttribute('Start') -cne 'demand' -or
    $xml.GetElementsByTagName('CustomAction').Count -ne 0 -or
    $files.Count -ne 1 -or $files[0].GetAttribute('Id') -cne 'SensorsExe' -or
    $files[0].GetAttribute('Name') -cne 'ChromaSensors.exe') {
    throw 'Identité, service ou contenu du MSI des sondes incorrect.'
}
$payload = Join-Path $extract 'File\SensorsExe'
if ((Get-FileHash -LiteralPath $payload).Hash -cne (Get-FileHash -LiteralPath $exe.FullName).Hash) {
    throw 'Le lecteur de sondes extrait du MSI ne correspond pas au binaire compilé.'
}
$msi
