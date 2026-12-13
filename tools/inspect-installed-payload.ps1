# Compare the staged release files with an installed Order payload without writing either tree.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$InstallDirectory,
    [Parameter(Mandatory)][string]$PayloadDirectory,
    [Parameter(Mandatory)][string]$ExpectedVersion
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'installer-artifacts.ps1')

$reference = Get-PlainArtifact $PayloadDirectory
$installed = Get-PlainArtifact $InstallDirectory
if (!$reference.PSIsContainer -or !$installed.PSIsContainer -or
    $reference.FullName -eq $installed.FullName) {
    throw 'Supply separate installed and reference payload directories.'
}

$payloadPaths = @(
    'order.exe'
    'release\LICENSE'
    'release\THIRD-PARTY-NOTICES.txt'
    'release\sbom.cdx.json'
)
$null = Assert-OrderExecutable (Join-Path $reference.FullName 'order.exe') $ExpectedVersion
$null = Assert-OrderExecutable (Join-Path $installed.FullName 'order.exe') $ExpectedVersion
$null = Get-PlainArtifact (Join-Path $reference.FullName 'release')
$expected = @{}
foreach ($relativePath in $payloadPaths) {
    $artifact = Get-PlainArtifact (Join-Path $reference.FullName $relativePath)
    if ($artifact.PSIsContainer -or $artifact.Length -eq 0) {
        throw "Missing release content: $relativePath"
    }
    $expected[$relativePath] = (Get-FileHash -LiteralPath $artifact.FullName -Algorithm SHA256).Hash
}

$actual = Get-ArtifactInventory $installed.FullName
if (!$actual.ContainsKey('uninstall.exe')) {
    throw 'Installed payload is missing its uninstaller.'
}
$actual.Remove('uninstall.exe')
Assert-ArtifactInventory $actual $expected 'Installed payload'
foreach ($relativePath in $payloadPaths) {
    Write-Output "SHA-256 $($actual[$relativePath])  $relativePath"
}
Write-Output "PASS installed Order $ExpectedVersion matches all four staged release files"
