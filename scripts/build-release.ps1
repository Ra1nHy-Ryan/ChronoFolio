# Explicit target keeps the static runtime flag off host tools and proc macros.
# Remap the home and source directories so the binary carries no developer paths.
[CmdletBinding()]
param([int] $Jobs = 4, [switch] $Online)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$previous = $env:CARGO_ENCODED_RUSTFLAGS
$existing = if ($previous) { $previous.Split([char]31) } elseif ($env:RUSTFLAGS) {
    $env:RUSTFLAGS -split '\s+' | Where-Object { $_ }
}
$flags = @($existing | Where-Object { $_ }) + @(
    "--remap-path-prefix=$HOME=build-user"
    "--remap-path-prefix=$($HOME.Replace('\','/'))=build-user"
    "--remap-path-prefix=$root=ChronoFolio"
    "-Ctarget-feature=+crt-static"
)
$buildArgs = @('build', '--release', '--locked', '-p', 'chronofolio-desktop', '-j', $Jobs.ToString(),
    '--target', 'x86_64-pc-windows-msvc')
if (-not $Online) { $buildArgs += '--offline' }
Push-Location -LiteralPath $root
try {
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
    & cargo @buildArgs
    if ($LASTEXITCODE) { throw "cargo build failed ($LASTEXITCODE)" }
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $previous
    Pop-Location
}
