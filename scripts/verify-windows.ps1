#Requires -Version 7.2
[CmdletBinding()]
param(
    [string] $Executable,
    [switch] $Visual
)
$ErrorActionPreference = 'Stop'
if (-not $Executable) {
    $profile = if ($Visual) {'debug'} else {'x86_64-pc-windows-msvc/release'}
    $Executable = Join-Path $PSScriptRoot "../target/$profile/ChronoFolio.exe"
}
$source = (Resolve-Path -LiteralPath $Executable).ProviderPath
$before = (Get-FileHash -LiteralPath $source).Hash
$release = (Get-Item -LiteralPath $source).VersionInfo
if ($release.ProductName -cne 'ChronoFolio' -or -not $release.FileVersion) {throw 'Missing executable version resources'}
Write-Output "Testing $source (SHA256 $before)"
# Each suite stages its own executable and workspace. Never send global input.
$names = @('journal-smoke', 'settings-smoke', 'data-smoke', 'resilience', 'smoke')
if ($Visual) { $names += 'ime-smoke' }
foreach ($name in $names) {
    $suite = Join-Path $PSScriptRoot "$name.ps1"
    & $suite -Executable $source -Screenshot:$Visual
    if ((Get-FileHash -LiteralPath $source).Hash -cne $before) {
        throw "Executable changed while running $name"
    }
}
Write-Output "PASS: all Windows suites on the same executable $before"
