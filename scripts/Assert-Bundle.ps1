#requires -Version 7.0
# Lire les conteneurs et la base MSI sans démarrer le programme d'installation.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Installer,
    [Parameter(Mandatory)][string]$Version,
    [Parameter(Mandatory)][string]$App,
    [Parameter(Mandatory)][string]$Sensors,
    [Parameter(Mandatory)][string]$Wix
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$file = Get-Item -LiteralPath $Installer
$info = $file.VersionInfo
if ($file.Name -cne "RustPilot-chroma-$Version-windows-x64-setup.exe" -or
    $info.ProductName -cne 'RustCore Chroma' -or $info.CompanyName -cne 'RustCore' -or
    $info.ProductVersion -cne $Version) { throw "Identité du programme d’installation incorrecte." }
$check = [IO.Directory]::CreateDirectory((Join-Path $PSScriptRoot ("..\target\bundle-check-" + [guid]::NewGuid().ToString('N')))).FullName
& dotnet $Wix burn extract $file.FullName -o "$check\packages" -oba "$check\ba"
if ($LASTEXITCODE) { throw "Extraction de contrôle de l’EXE impossible." }
[xml]$xml = Get-Content -LiteralPath "$check\ba\manifest.xml" -Raw
$burn = $xml.BurnManifest
if ($burn.Win64 -ne 'yes' -or $burn.Registration.Version -ne $Version -or
    $burn.RelatedBundle.Id -ne '{555EE472-8024-4850-B5C8-D413F04469BF}' -or
    $burn.Container.Attached -ne 'yes' -or $burn.Payload.Count -ne 2 -or
    $burn.Chain.ChildNodes.Count -ne 2 -or $burn.Chain.MsiPackage.Count -ne 2 -or
    $xml.SelectNodes('//*[@DownloadUrl]').Count -or
    @(Get-ChildItem "$check\packages" -Recurse -File -Force).Count -ne 2) {
    throw 'La distribution doit contenir exactement deux paquets MSI intégrés.'
}
$expected = @(
    @{id='Sensors'; file=$Sensors; machine='yes'; upgrade='{B5E21635-9EE8-4B3B-ACC8-37439964467B}'},
    @{id='Chroma'; file=$App; machine='no'; upgrade='{4014704B-0101-4E68-A283-F7B91861CDC1}'}
)
for ($i=0; $i -lt $expected.Count; $i++) {
    $want = $expected[$i]
    $pkg = $burn.Chain.MsiPackage[$i]
    $payload = @($burn.Payload | Where-Object Id -eq $want.id)
    if ($pkg.Id -cne $want.id -or $pkg.PerMachine -ne $want.machine -or $pkg.Vital -ne 'yes' -or
        $pkg.GetAttribute('InstallCondition') -or $pkg.Permanent -ne 'no' -or $pkg.Version -ne $Version -or
        $pkg.UpgradeCode -ne $want.upgrade -or $pkg.PayloadRef.Id -cne $want.id -or
        !($pkg.MsiProperty | Where-Object { $_.Id -eq 'ARPSYSTEMCOMPONENT' -and $_.Value -eq '1' }) -or
        $payload.Count -ne 1 -or $payload[0].Packaging -ne 'embedded' -or
        $payload[0].FilePath -cne [IO.Path]::GetFileName($want.file)) { throw "Paquet $i non conforme." }
    $path = Join-Path "$check\packages\WixAttachedContainer" $payload[0].FilePath
    if ((Get-FileHash -LiteralPath $path).Hash -cne (Get-FileHash -LiteralPath $want.file).Hash) {
        throw "Le paquet $i a changé pendant l’assemblage."
    }
}

# Les droits et privilèges du service ne sont pas restitués par WiX decompile.
function Read-MsiRows([string]$Sql) {
    $view = $db.OpenView($Sql)
    [void]$view.Execute()
    try {
        while ($null -ne ($row = $view.Fetch())) {
            $fields = for ($i=1; $i -le $row.GetType().InvokeMember('FieldCount','GetProperty',$null,$row,$null); $i++) {
                $row.GetType().InvokeMember('StringData','GetProperty',$null,$row,@($i))
            }
            $fields -join '|'
        }
    } finally { [void]$view.Close() }
}
$msi = New-Object -ComObject WindowsInstaller.Installer
$db = $msi.OpenDatabase((Join-Path $check 'packages\WixAttachedContainer\ChromaSensors.msi'), 0)
$permissions = @(Read-MsiRows 'SELECT `LockObject`,`SDDLText` FROM `MsiLockPermissionsEx`')
$expectedAcl = @(
    'SensorsDirectory|D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x001200A9;;;IU)',
    'SensorsExe|D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;0x001200A9;;;IU)',
    'SensorsService|D:P(A;;0x000F01FF;;;SY)(A;;0x000F01FF;;;BA)(A;;0x00000115;;;IU)'
)
if ((Compare-Object $permissions $expectedAcl -CaseSensitive) -or
    (Read-MsiRows 'SELECT `Condition` FROM `LaunchCondition`') -cne 'NOT WIX_DOWNGRADE_DETECTED' -or
    (Read-MsiRows 'SELECT * FROM `MsiServiceConfig`') -cne 'RustCoreChromaSensors.RP|RustCoreChromaSensors|5|6|SeChangeNotifyPrivilege|SensorsReader' -or
    (Read-MsiRows 'SELECT * FROM `ServiceControl`') -cne 'SensorsControl|RustCoreChromaSensors|162||1|SensorsReader') {
    throw 'Autorisations, privilèges ou désinstallation des sondes incorrects.'
}
