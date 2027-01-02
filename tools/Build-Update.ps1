#requires -Version 7.0
[CmdletBinding()]
param(
    [string]$Dist = (Join-Path $PSScriptRoot '..\update-out'),
    [string]$Wix
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$out = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Dist)
if ((Test-Path -LiteralPath $out) -and (Get-ChildItem -LiteralPath $out -Force)) {
    throw 'Le répertoire de distribution doit être vide.'
}
$target = Join-Path $root 'target'
$triple = 'x86_64-pc-windows-msvc'
if ($Wix) {
    $Wix = (Resolve-Path -LiteralPath $Wix).Path
} elseif ($env:CI -or $env:GITHUB_ACTIONS) {
    $Wix = & (Join-Path $PSScriptRoot 'Get-Wix.ps1')
}
$previousFlags = $env:CARGO_ENCODED_RUSTFLAGS
$previousTemplate = $env:CHROMA_AURA_TEMPLATE
$previousSensorsTemplate = $env:CHROMA_SENSORS_TEMPLATE
Push-Location -LiteralPath $root
try {
    # Cargo sépare les arguments encodés par ASCII 31, y compris si le chemin
    # d'un dépôt, du cache ou du profil contient des espaces.
    $flags = @()
    if ($previousFlags) { $flags += $previousFlags }
    elseif ($env:RUSTFLAGS) { $flags += -split $env:RUSTFLAGS }
    $paths = [ordered]@{
        '/user' = $env:USERPROFILE
        '/cargo' = $env:CARGO_HOME
        '/rustup' = $env:RUSTUP_HOME
        '/src' = $root
    }
    foreach ($entry in $paths.GetEnumerator()) {
        if (!$entry.Value) { continue }
        $prefix = $entry.Value.TrimEnd('\', '/')
        $flags += "--remap-path-prefix=$prefix=$($entry.Key)"
        $flags += "--remap-path-prefix=$($prefix.Replace('\', '/'))=$($entry.Key)"
    }
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
    # Le relais doit être construit sans modèle hérité avant de l'incorporer à Chroma.
    $env:CHROMA_AURA_TEMPLATE = $null
    $env:CHROMA_SENSORS_TEMPLATE = $null
    $build = @('build', '--release', '--locked', '--target', $triple, '--target-dir', $target)
    & cargo @build --bin ChromaAura --bin ChromaSensors
    if ($LASTEXITCODE -ne 0) { throw "Échec de compilation des composants Windows ($LASTEXITCODE)." }
    $bin = Join-Path $target "$triple\release"
    $env:CHROMA_AURA_TEMPLATE = & (Join-Path $root 'scripts\Build-AuraTemplate.ps1') -Bin $bin -Wix $Wix
    $env:CHROMA_SENSORS_TEMPLATE = & (Join-Path $root 'scripts\Build-SensorsTemplate.ps1') -Bin $bin -Wix $Wix
    & cargo @build --bin RustCoreChroma --bin chroma-cli
    if ($LASTEXITCODE -ne 0) { throw "Échec de compilation de Chroma ($LASTEXITCODE)." }
    if ($env:GITHUB_ACTIONS -eq 'true') {
        & cargo test --release --locked --target $triple --target-dir $target --lib --bin RustCoreChroma --bin ChromaSensors -- embedded:: embedded_ui_ razer:: inventory:: update:: cooling::tests:: cooling::sensors:: lease::setup:: cooling::kraken::onboard::tests:: desktop_access:: lighting::tests::ar42_ lighting::tests::manual_refresh lighting::tests::interrupted_profile
        if ($LASTEXITCODE -ne 0) { throw "Échec des tests sans matériel ($LASTEXITCODE)." }
    }
    & (Join-Path $root 'scripts\Assert-CleanPayload.ps1') -Dist $bin
    [void][IO.Directory]::CreateDirectory($out)
    foreach ($name in 'RustCoreChroma.exe', 'chroma-cli.exe') {
        Copy-Item -LiteralPath (Join-Path $bin $name) -Destination $out
    }
} finally {
    $env:CHROMA_AURA_TEMPLATE = $previousTemplate
    $env:CHROMA_SENSORS_TEMPLATE = $previousSensorsTemplate
    $env:CARGO_ENCODED_RUSTFLAGS = $previousFlags
    Pop-Location
}
