#Requires -Version 7.2
# Recheck a locally built ZIP against this checkout without touching portable/data.
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $Archive,
    [switch] $Smoke
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$source = (Resolve-Path -LiteralPath $Archive).ProviderPath
$root = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$expected = Join-Path $root 'target/x86_64-pc-windows-msvc/release/ChronoFolio.exe'
$expectedHash = (Get-FileHash -LiteralPath $expected -Algorithm SHA256).Hash
$guideHash = (Get-FileHash -LiteralPath (Join-Path $root 'docs/guide.md') -Algorithm SHA256).Hash
$archiveHash = (Get-FileHash -LiteralPath $source -Algorithm SHA256).Hash.ToLowerInvariant()
if ([IO.File]::ReadAllText("$source.sha256").TrimEnd() -cne "$archiveHash  $([IO.Path]::GetFileName($source))") {
    throw 'The archive checksum or filename differs from the sidecar.'
}

$target = Get-Item -LiteralPath (Join-Path $root 'target')
if ($target.Attributes -band [IO.FileAttributes]::ReparsePoint) {
    throw 'The verification folder must be a local directory.'
}
$folder = New-Item -ItemType Directory -Path (Join-Path $target.FullName ('verify-zip-' + [guid]::NewGuid().ToString('N')))
$seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
$zip = [IO.Compression.ZipFile]::OpenRead($source)
try {
    foreach ($entry in $zip.Entries) {
        $name = $entry.FullName
        if (-not $seen.Add($name) -or $name -cnotmatch '^ChronoFolio/(ChronoFolio\.exe|使用说明\.md|THIRD-PARTY-NOTICES\.md|licenses/.+)$' -or
            $name -match '[:\\]|(^|/)(\.{1,2}|data|node_modules)(/|$)|\.(pdb|dll|ps1|cmd|bat)$' -or
            $entry.LastWriteTime.DateTime -ne [DateTime]::new(1980, 1, 1)) {
            throw "Unexpected entry in archive: $name"
        }
        $path = [IO.Path]::GetFullPath($name, $folder.FullName)
        if (-not $path.StartsWith($folder.FullName + '\', [StringComparison]::OrdinalIgnoreCase)) {
            throw 'The extracted path is outside the fresh verification folder.'
        }
        $null = [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($path))
        [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $path, $false)
        if ((Get-Item -LiteralPath $path).Length -ne $entry.Length) { throw "Truncated entry: $name" }
    }
} finally {
    $zip.Dispose()
}

$bundle = Join-Path $folder.FullName 'ChronoFolio'
$exe = Join-Path $bundle 'ChronoFolio.exe'
if ((Get-FileHash -LiteralPath (Join-Path $bundle 'licenses/ChronoFolio/LICENSE')).Hash -cne
    (Get-FileHash -LiteralPath (Join-Path $root 'LICENSE')).Hash) {
    throw 'The packaged MIT license differs from the repository.'
}
if ((Get-FileHash -LiteralPath $exe).Hash -cne $expectedHash -or
    (Get-FileHash -LiteralPath (Join-Path $bundle '使用说明.md')).Hash -cne $guideHash) {
    throw 'The packaged executable or user guide differs from the checkout.'
}
$notices = [IO.File]::ReadAllText((Join-Path $bundle 'THIRD-PARTY-NOTICES.md'))
if ($notices -match '本地未找到|缺少声明|本地工具链缺少|[A-Z]:[/\\]Users[/\\]') {
    throw 'The archive has incomplete dependency records or includes a local build path.'
}
foreach ($link in [regex]::Matches($notices, '\]\((licenses/[^)]+)\)')) {
    if (-not (Test-Path -LiteralPath (Join-Path $bundle $link.Groups[1].Value))) {
        throw "Missing license referenced by $($link.Value)"
    }
}
if (-not $seen.Contains('ChronoFolio/licenses/assets/LICENSE-Lucide') -or
    -not $seen.Contains('ChronoFolio/licenses/rust/COPYRIGHT-library.html')) {
    throw 'Required license files are missing.'
}
Write-Output "PASS: $($seen.Count) files, checksum $archiveHash, executable $expectedHash"
Write-Output "Checked bundle: $bundle"
if ($Smoke) {
    & (Join-Path $PSScriptRoot 'verify-windows.ps1') -Executable $exe
}
