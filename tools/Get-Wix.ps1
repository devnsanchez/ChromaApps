#requires -Version 7.0
# Les deux MSI utilisent la même archive WiX vérifiée, sans installation globale.
[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$target = Join-Path $PSScriptRoot '..\target'
$tools = [IO.Directory]::CreateDirectory((Join-Path $target ("wix-ci-" + [guid]::NewGuid().ToString('N')))).FullName
$zip = Join-Path $target 'wix.5.0.2.nupkg'
$url = 'https://api.nuget.org/v3-flatcontainer/wix/5.0.2/wix.5.0.2.nupkg'
$sha256 = 'f30ef0c74e2a986126539c5780be93ac24e8136eaf723b1937b26272703ae173'
if (!(Test-Path -LiteralPath $zip -PathType Leaf)) {
    Invoke-WebRequest -Uri $url -OutFile $zip -MaximumRetryCount 3
}
if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $sha256) {
    throw 'Empreinte du paquet NuGet WiX incorrecte.'
}
[IO.Compression.ZipFile]::ExtractToDirectory($zip, $tools)
$wix = Join-Path $tools 'tools\net6.0\any\wix.dll'
if (!(Test-Path -LiteralPath $wix -PathType Leaf)) { throw 'WiX absent du paquet.' }
$wix
