#requires -Version 7.0
# Installateur hors ligne unique. Les deux MSI restent dans target.
[CmdletBinding()]
param(
    [string]$Dist = (Join-Path $PSScriptRoot '..\update-out'),
    [string]$Output = (Join-Path $PSScriptRoot '..'),
    [string]$Wix,
    [string]$Archive,
    [string]$SensorsBin = (Join-Path $PSScriptRoot '..\target\x86_64-pc-windows-msvc\release')
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$Dist = (Resolve-Path -LiteralPath $Dist).Path
$version = (Select-String -Path "$root\Cargo.toml" -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
if ($version -notmatch '^\d{1,3}\.\d{1,3}\.\d{1,5}$') { throw 'Version MSI invalide.' }
$Output = [IO.Directory]::CreateDirectory($Output).FullName
$stage = [IO.Directory]::CreateDirectory((Join-Path $root ('target\chroma-bundle-' + [guid]::NewGuid().ToString('N')))).FullName
$msi = Join-Path $stage 'Chroma.msi'
$name = "RustPilot-chroma-$version-windows-x64-setup.exe"
$exe = Join-Path $stage $name
$sensorExe = Join-Path $SensorsBin 'ChromaSensors.exe'
foreach ($file in @("$Dist\RustCoreChroma.exe", "$Dist\chroma-cli.exe", $sensorExe)) {
    if ((Get-Item -LiteralPath $file).VersionInfo.ProductVersion -cne $version) {
        throw "Version différente de $version. Recompiler le logiciel avec Build-Update.ps1."
    }
}
& (Join-Path $root 'scripts\Assert-CleanPayload.ps1') -Dist $Dist
if (!$Wix) {
    $Wix = & (Join-Path $PSScriptRoot 'Get-Wix.ps1')
}
& dotnet $Wix build "$root\scripts\Chroma.wxs" -arch x64 -d "Version=$version" -d "Root=$root" -d "Dist=$Dist" -pdbtype none -o $msi
if ($LASTEXITCODE -or !(Test-Path -LiteralPath $msi)) { throw 'Échec de création du MSI.' }
& (Join-Path $root 'scripts\Assert-Installer.ps1') -Installer $msi -Dist $Dist -Version $version -Wix $Wix
Copy-Item -LiteralPath $sensorExe -Destination $stage
$sensors = & "$root\scripts\Build-SensorsTemplate.ps1" -Wix $Wix -Bin $stage -BundleVersion $version
$extension = & "$PSScriptRoot\Get-Wix.ps1" -BootstrapperApplication
# Extraire le PNG de 64 pixels déjà présent dans l'icône de Chroma.
$ico = [IO.File]::ReadAllBytes("$root\assets\Chroma.ico")
$logo = Join-Path $stage 'Chroma.png'
for ($n = 0; $n -lt [BitConverter]::ToUInt16($ico, 4); $n++) {
    $entry = 6 + 16 * $n
    if ($ico[$entry] -eq 64 -and $ico[$entry+1] -eq 64) {
        $offset = [BitConverter]::ToUInt32($ico, $entry+12)
        $length = [BitConverter]::ToUInt32($ico, $entry+8)
        [IO.File]::WriteAllBytes($logo, $ico[$offset..($offset+$length-1)])
        break
    }
}
& dotnet $Wix build "$root\scripts\ChromaBundle.wxs" -arch x64 -ext $extension -d "Version=$version" `
    -d "Root=$root" -d "Logo=$logo" -d "App=$msi" -d "Sensors=$sensors" -pdbtype none -intermediateFolder "$stage\obj" -o $exe
if ($LASTEXITCODE -or !(Test-Path -LiteralPath $exe)) { throw "Échec de création de l’installateur." }
& "$root\scripts\Assert-Bundle.ps1" -Installer $exe -Version $version -App $msi -Sensors $sensors -Wix $Wix
Copy-Item -LiteralPath $exe -Destination $Output
Get-FileHash -LiteralPath (Join-Path $Output $name)
