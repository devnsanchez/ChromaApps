[CmdletBinding()]
param([string]$Archive)
$ErrorActionPreference = 'Stop'
# Pilote facultatif du témoin et du menu du PG32UCDMR. Aucun changement de PATH.
$release = 'https://github.com/ASUS-Display/asus-display-control/releases/download/v1.0.0/dwc_win.zip'
$hash = '1B93224DFE660BCC8C5E3A0FD85A0D1BADE9D06D45D1469F75D069E480282A02'
$stage = New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ("chroma-display-"+[guid]::NewGuid().ToString("N")))
$zip = Join-Path $stage.FullName 'dwc_win.zip'
if ($Archive) {
    Copy-Item -LiteralPath $Archive -Destination $zip
} else {
    Invoke-WebRequest -Uri $release -OutFile $zip -TimeoutSec 45 -UseBasicParsing
}
if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $hash) { throw 'Archive ASUS non reconnue.' }
Expand-Archive -LiteralPath $zip -DestinationPath $stage.FullName
$source = Join-Path $stage.FullName 'dwc\win-x64'
$files = foreach ($name in 'dwc.exe','AsusDisplayControlAPI.dll','AsusDisplayMonitorInfo.dll','msvcp140.dll','vcruntime140.dll','vcruntime140_1.dll') {
    $file = Get-Item -LiteralPath (Join-Path $source $name)
    $signature = Get-AuthenticodeSignature -FilePath $file.FullName
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.GetNameInfo('SimpleName',$false) -notin 'ASUSTeK COMPUTER INC.','Microsoft Windows') {
        throw "Signature non reconnue pour $name"
    }
    $file
}
$dest = Join-Path $env:LOCALAPPDATA 'RustCore Chroma\DisplayControl\1.0.0'
if (!(Test-Path -LiteralPath $dest)) { $null = New-Item -ItemType Directory -Path $dest -Force }
foreach ($file in $files) {
    $output = Join-Path $dest $file.Name
    if (Test-Path -LiteralPath $output) {
        if ((Get-FileHash -LiteralPath $output).Hash -ne (Get-FileHash -LiteralPath $file.FullName).Hash) {
            throw "Fichier existant différent. Vérifier $output"
        }
    } else {
        Copy-Item -LiteralPath $file.FullName -Destination $output
    }
}
Write-Output "ASUS Display Control v1.0.0 disponible dans $dest"
