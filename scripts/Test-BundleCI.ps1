#requires -Version 7.4
# Réservé à qualifier-bundle.yml. Un serveur GitHub jetable par scénario.
[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (!$IsWindows -or ![Environment]::Is64BitProcess -or
    $env:CI -cne 'true' -or $env:GITHUB_ACTIONS -cne 'true' -or
    $env:RUNNER_ENVIRONMENT -cne 'github-hosted' -or $env:RUNNER_OS -cne 'Windows' -or
    $env:RUNNER_ARCH -cne 'X64' -or $env:GITHUB_EVENT_NAME -cne 'workflow_dispatch' -or
    $env:GITHUB_REPOSITORY -cne 'devnsanchez/RustCore-Chroma' -or $env:GITHUB_REF -cne 'refs/heads/main' -or
    $env:GITHUB_WORKFLOW_REF -cne 'devnsanchez/RustCore-Chroma/.github/workflows/qualifier-bundle.yml@refs/heads/main' -or
    $env:GITHUB_SHA -cnotmatch '\A[0-9a-f]{40}\z' -or $env:GITHUB_WORKFLOW_SHA -cne $env:GITHUB_SHA -or
    $env:GITHUB_RUN_ID -notmatch '\A[1-9][0-9]+\z' -or !$env:RUNNER_TEMP -or !$env:GITHUB_WORKSPACE -or
    $PSScriptRoot -ne (Join-Path $env:GITHUB_WORKSPACE 'scripts') -or $env:GH_TOKEN -or $env:GITHUB_TOKEN -or
    $env:MODE -cnotin 'fresh','upgrade','upgrade-bundle','rollback' -or $env:EXPECTED -notmatch '\A[a-f0-9]{64}\z' -or
    $env:EXPECTED -match '^0+$' -or (Get-CimInstance Win32_OperatingSystem).ProductType -ne 3 -or
    [Environment]::OSVersion.Version.Build -ne 26100 -or
    !([Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())).IsInRole(
        [Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Ce banc exige le workflow de qualification sur un serveur GitHub hébergé Windows 2025, sans jeton.'
}

$name = 'RustCore Chroma'
$version = '1.1.4'
$bundle = Join-Path $env:RUNNER_TEMP "RustPilot-chroma-$version-windows-x64-setup.exe"
$oldName = 'RustPilot-chroma-1.0.0-windows-x64.msi'
$old = Join-Path $env:RUNNER_TEMP $oldName
$oldSha = '3a38451719788c7ce87eb6178f2ccb818c91144e6c46b5380b2f90a794995935'
$appFamily = '{4014704B-0101-4E68-A283-F7B91861CDC1}'
$sensorFamily = '{B5E21635-9EE8-4B3B-ACC8-37439964467B}'
$service = 'RustCoreChromaSensors'
$serviceKey = "HKLM:\SYSTEM\CurrentControlSet\Services\$service"
$registry = 'HKCU:\Software\RustCore\Chroma\Installer'
$appDir = Join-Path $env:LOCALAPPDATA "Programs\$name"
$sensorDir = Join-Path $env:ProgramFiles "$name Sensors"
$sensorExe = Join-Path $sensorDir 'ChromaSensors.exe'
$appExe = Join-Path $appDir 'RustCoreChroma.exe'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) "$name.lnk"
$data = Join-Path $env:LOCALAPPDATA $name
$markers = @{}
$installer = New-Object -ComObject WindowsInstaller.Installer
$watch = 'qualification-' + [guid]::NewGuid().ToString('N')

function Open-PinnedFile([string]$Path, [string]$Sha256) {
    $entry = Get-Item -LiteralPath $Path -Force
    if ($entry.PSIsContainer -or $entry.FullName -ne $Path -or $Path -notmatch '^[a-z]:\\[^:]+$') {
        throw 'Fichier local absolu requis.'
    }
    for ($parent = $entry; $parent; $parent = $parent -is [IO.DirectoryInfo] ? $parent.Parent : $parent.Directory) {
        if ($parent.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Lien de fichiers interdit.' }
    }
    $stream = [IO.File]::Open($Path, 'Open', 'Read', 'Read')
    try {
        if ((Get-FileHash -InputStream $stream).Hash -ne $Sha256) { throw 'Empreinte invalide.' }
        return $stream
    } catch { $stream.Dispose(); throw }
}

function Assert-NoLaunch {
    if ((Get-Process -Name RustCoreChroma,chroma-cli,ChromaSensors,ChromaAura -ErrorAction SilentlyContinue) -or
        (Get-Event -SourceIdentifier $watch -ErrorAction SilentlyContinue)) {
        throw "Lancement inattendu de Chroma ou d’un composant matériel."
    }
}

function Assert-Settings {
    foreach ($path in $markers.Keys) {
        if ((Get-FileHash -LiteralPath $path).Hash -cne $markers[$path]) { throw 'Réglages fictifs altérés.' }
    }
}

function Get-ChromaEntries {
    foreach ($root in 'HKCU:\Software','HKLM:\Software','HKLM:\Software\WOW6432Node') {
        $key = "$root\Microsoft\Windows\CurrentVersion\Uninstall"
        if (Test-Path -LiteralPath $key) {
            foreach ($item in Get-ChildItem -LiteralPath $key) {
                if ($item.GetValue('DisplayName') -like 'RustCore Chroma*' -and
                    $item.GetValue('SystemComponent') -ne 1) { $item }
            }
        }
    }
}

function Assert-Clean {
    Assert-NoLaunch
    Assert-Settings
    foreach ($path in $registry,$appDir,$shortcut,$sensorDir,$serviceKey) {
        if (Test-Path -LiteralPath $path) { throw "Élément résiduel ou préexistant : $path" }
    }
    if (@($installer.RelatedProducts($appFamily)).Count -or @($installer.RelatedProducts($sensorFamily)).Count -or
        @(Get-ChromaEntries).Count -or (Get-CimInstance Win32_Service -Filter "Name='$service'")) {
        throw 'Installation résiduelle ou préexistante.'
    }
}

function Assert-Product([string]$Family, [string]$VersionExpected) {
    $products = @($installer.RelatedProducts($Family))
    if ($products.Count -ne 1 -or $installer.ProductState($products[0]) -ne 5 -or
        $installer.ProductInfo($products[0], 'VersionString') -cne $VersionExpected) {
        throw "Famille MSI $Family incorrecte."
    }
}

function Assert-Installed([string]$ExpectedVersion) {
    Assert-NoLaunch
    Assert-Settings
    Assert-Product $appFamily $ExpectedVersion
    Assert-Product $sensorFamily $ExpectedVersion
    if ((Get-ItemPropertyValue -LiteralPath $registry -Name Version) -cne $ExpectedVersion -or
        !(Test-Path -LiteralPath $shortcut -PathType Leaf)) { throw 'Application ou raccourci absent.' }
    foreach ($binary in $appExe,(Join-Path $appDir 'chroma-cli.exe'),$sensorExe) {
        $file = Get-Item -LiteralPath $binary
        if ($file.VersionInfo.ProductVersion -cne $ExpectedVersion -or $file.VersionInfo.ProductName -cne $name -or
            $file.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Exécutable installé incorrect.' }
        Write-Host "$($file.Name) · SHA-256 $((Get-FileHash -LiteralPath $binary).Hash)"
    }
    $visible = @(Get-ChromaEntries)
    if ($visible.Count -ne 1 -or $visible[0].GetValue('DisplayName') -cne $name -or
        $visible[0].GetValue('DisplayVersion') -cne $ExpectedVersion -or
        $visible[0].GetValue('QuietUninstallString') -notlike '*-setup.exe*/uninstall /quiet') {
        throw 'Une seule entrée de désinstallation du paquet complet est attendue.'
    }
    $reader = Get-CimInstance Win32_Service -Filter "Name='$service'"
    if (!$reader -or $reader.State -ne 'Stopped' -or $reader.StartMode -ne 'Manual' -or
        $reader.StartName -ne 'LocalSystem' -or $reader.PathName -ne ('"' + $sensorExe + '"') -or
        $reader.ServiceType -ne 'Own Process' -or $reader.DesktopInteract -or
        ((Get-ItemPropertyValue -LiteralPath $serviceKey -Name RequiredPrivileges) -join ',') -cne 'SeChangeNotifyPrivilege') {
        throw 'Le lecteur doit être un processus LocalSystem arrêté, limité et à la demande.'
    }
    $sddl = (& "$env:SystemRoot\System32\sc.exe" sdshow $service | Out-String).Trim()
    if ($LASTEXITCODE -or !$sddl) { throw 'Lecture des droits du service impossible.' }
    $acl = [Security.AccessControl.RawSecurityDescriptor]::new($sddl).DiscretionaryAcl
    $rights = @{ 'S-1-5-18'=0xF01FF; 'S-1-5-32-544'=0xF01FF; 'S-1-5-4'=0x115 }
    foreach ($ace in $acl) {
        $sid = $ace.SecurityIdentifier.Value
        if ($ace.AceType -ne 'AccessAllowed' -or !$rights.ContainsKey($sid) -or $ace.AccessMask -ne $rights[$sid]) {
            throw 'Droits du service non conformes.'
        }
        $rights.Remove($sid)
    }
    if ($rights.Count) { throw 'Droits du service incomplets.' }
    Write-Host 'Deux MSI, une désinstallation, service à la demande et droits de lecture vérifiés.'
}

Assert-Clean
if (Test-Path -LiteralPath $data) { throw 'Profil préexistant.' }
$candidate = Open-PinnedFile $bundle $env:EXPECTED
$previous = $null
$subscribed = $false
try {
    $info = [Diagnostics.FileVersionInfo]::GetVersionInfo($bundle)
    if ($info.ProductName -cne $name -or $info.CompanyName -cne 'RustCore' -or
        $info.ProductVersion -cne $version -or (Get-AuthenticodeSignature -LiteralPath $bundle).Status -ne 'NotSigned') {
        throw 'Ce banc exige le candidat non signé de Chroma 1.1.4.'
    }
    $query = "SELECT * FROM Win32_ProcessStartTrace WHERE ProcessName='RustCoreChroma.exe' OR ProcessName='chroma-cli.exe' OR ProcessName='ChromaSensors.exe' OR ProcessName='ChromaAura.exe'"
    $null = Register-CimIndicationEvent -SourceIdentifier $watch -Query $query
    $subscribed = $true
    if ($env:MODE -ceq 'upgrade') {
        if (Test-Path -LiteralPath $old) { throw 'Destination MSI occupée.' }
        $tag = 'windows-3b91e319171230ee85fa0b86dab07e6c411822a3'
        Invoke-WebRequest "https://github.com/devnsanchez/RustCore-Chroma/releases/download/$tag/$oldName" -OutFile $old -MaximumRetryCount 2
        $previous = Open-PinnedFile $old $oldSha
        $argsMsi = @('/i', ('"' + $old + '"'), '/qn', '/norestart', 'REBOOT=ReallySuppress', 'MSIRESTARTMANAGERCONTROL=Disable')
        $setup = Start-Process -FilePath "$env:SystemRoot\System32\msiexec.exe" -ArgumentList $argsMsi -WindowStyle Hidden -Wait -PassThru
        if ($setup.ExitCode -ne 0) { throw "Installation MSI 1.0.0 impossible ($($setup.ExitCode))." }
        Assert-NoLaunch
        Assert-Product $appFamily '1.0.0'
        if ((Get-FileHash -LiteralPath $appExe).Hash -ne '466ed7517e71c0a53891726d667405fb447e6a6b31bb5b5582972531635fbcad') {
            throw 'Exécutable de référence incorrect.'
        }
    }
    if ($env:MODE -ceq 'upgrade-bundle') {
        $tag = 'windows-ad56d6a77bafa89cd33a80d1ea148718ff16b55c'
        $oldName = 'RustPilot-chroma-1.1.3-windows-x64-setup.exe'
        $old = Join-Path $env:RUNNER_TEMP $oldName
        if (Test-Path -LiteralPath $old) { throw 'Destination EXE occupée.' }
        Invoke-WebRequest "https://github.com/devnsanchez/RustCore-Chroma/releases/download/$tag/$oldName" -OutFile $old -MaximumRetryCount 2
        $previous = Open-PinnedFile $old '41a2b130651d969c6ea07bf99dc446b5af516099fe8519f68e1ebfd1c9f44371'
        $setup = Start-Process -FilePath $old -ArgumentList '/quiet','/norestart' -WindowStyle Hidden -Wait -PassThru
        if ($setup.ExitCode -ne 0) { throw "Installation EXE 1.1.3 impossible ($($setup.ExitCode))." }
        Assert-Installed '1.1.3'
    }
    if ($env:MODE -cne 'fresh') {
        [void][IO.Directory]::CreateDirectory($data)
        foreach ($file in 'settings.json','settings.previous.json') {
            $marker = Join-Path $data $file
            if (Test-Path -LiteralPath $marker) { throw 'Réglages préexistants.' }
            [IO.File]::WriteAllText($marker, (@{version=1;active=[guid]::NewGuid().ToString('N')} | ConvertTo-Json -Compress))
            $markers[$marker] = (Get-FileHash -LiteralPath $marker).Hash
        }
    }
    if ($env:MODE -ceq 'rollback') {
        # Un fichier inoffensif empêche la création du dossier du second MSI.
        [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($appDir))
        $blocker = [IO.File]::Open($appDir, 'CreateNew', 'Write', 'Read')
        try {
            $log = Join-Path $env:RUNNER_TEMP 'chroma-rollback.log'
            $setup = Start-Process -FilePath $bundle -ArgumentList '/quiet','/norestart','/log',('"' + $log + '"') -WindowStyle Hidden -Wait -PassThru
            $trace = Get-Content -LiteralPath $log -Raw
            if (!$setup.ExitCode -or $trace -notmatch 'Applied execute package: Sensors, result: 0x0,' -or
                $trace -notmatch 'Applied rollback package: Sensors, result: 0x0,') {
                throw 'Annulation du premier MSI après échec du second non démontrée.'
            }
        } finally { $blocker.Dispose() }
        Remove-Item -LiteralPath $appDir
    } else {
        $setup = Start-Process -FilePath $bundle -ArgumentList '/quiet','/norestart' -WindowStyle Hidden -Wait -PassThru
        if ($setup.ExitCode -ne 0) { throw "Installation impossible ($($setup.ExitCode))." }
        Assert-Installed $version
        $remove = Start-Process -FilePath $bundle -ArgumentList '/uninstall','/quiet','/norestart' -WindowStyle Hidden -Wait -PassThru
        if ($remove.ExitCode -ne 0) { throw "Désinstallation impossible ($($remove.ExitCode))." }
    }
    Start-Sleep -Seconds 2
    Assert-Clean
    Write-Host "Chroma $version · $env:MODE · $env:EXPECTED · OK"
} finally {
    if ($subscribed) { Unregister-Event -SourceIdentifier $watch }
    if ($previous) { $previous.Dispose() }
    $candidate.Dispose()
}
