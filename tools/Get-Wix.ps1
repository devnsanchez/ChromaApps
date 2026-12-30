#requires -Version 7.0
# WiX et son extension Burn sont vérifiés sans installation globale.
[CmdletBinding()]
param([switch]$BootstrapperApplication)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$target = Join-Path $PSScriptRoot '..\target'
$tools = [IO.Directory]::CreateDirectory((Join-Path $target ("wix-ci-" + [guid]::NewGuid().ToString('N')))).FullName
if ($BootstrapperApplication) {
    $name = 'wixtoolset.bootstrapperapplications.wixext'
    $dll = 'wixext5\WixToolset.BootstrapperApplications.wixext.dll'
    $sha256 = '29c693cee4862760281c06858cc14c4aaaf077bd38df13d0652468af4492d644'
} else {
    $name = 'wix'
    $dll = 'tools\net6.0\any\wix.dll'
    $sha256 = 'f30ef0c74e2a986126539c5780be93ac24e8136eaf723b1937b26272703ae173'
}
$zip = Join-Path $target "$name.5.0.2.nupkg"
$url = "https://api.nuget.org/v3-flatcontainer/$name/5.0.2/$name.5.0.2.nupkg"
if (!(Test-Path -LiteralPath $zip -PathType Leaf)) {
    Invoke-WebRequest -Uri $url -OutFile $zip -MaximumRetryCount 3
}
if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $sha256) {
    throw 'Empreinte du paquet NuGet WiX incorrecte.'
}
[IO.Compression.ZipFile]::ExtractToDirectory($zip, $tools)
$wix = Join-Path $tools $dll
if (!(Test-Path -LiteralPath $wix -PathType Leaf)) { throw 'WiX absent du paquet.' }
$wix
