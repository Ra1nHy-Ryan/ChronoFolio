#Requires -Version 7.2
[CmdletBinding()]
param(
    [string] $Executable = 'target/x86_64-pc-windows-msvc/release/ChronoFolio.exe',
    [string] $OutputDirectory = 'target/dist',
    [string] $Version,
    [string] $Guide = 'docs/guide.md',
    # Local verification only. A file containing private build paths is not distribution-ready.
    [switch] $AllowEmbeddedBuildPaths
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

. (Join-Path $PSScriptRoot 'notices.ps1')

function Assert-WindowsX64([string] $Path) {
    $image = [System.Reflection.PortableExecutable.PEReader]::new([IO.File]::OpenRead($Path))
    try {
        $headers = $image.PEHeaders
        $pe = $headers.PEHeader
        if ($null -eq $pe -or $headers.CoffHeader.Machine -ne 'Amd64' -or
            $pe.Magic -ne 'PE32Plus' -or $pe.Subsystem -ne 'WindowsGui') {
            throw 'Expected a Windows x64 PE32+ GUI executable.'
        }
        # The test workstation has Visual Studio installed. Catch external VC
        # runtime requirements here, even when the GUI launches on this PC.
        $table = $pe.ImportTableDirectory
        [byte[]]$descriptors = $image.GetSectionData($table.RelativeVirtualAddress).GetContent(0, $table.Size)
        for ($pos = 0; $pos + 20 -le $descriptors.Length; $pos += 20) {
            $nameRva = [BitConverter]::ToInt32($descriptors, $pos + 12)
            if (!$nameRva) { return }
            $section = $image.GetSectionData($nameRva)
            [byte[]]$bytes = $section.GetContent(0, [Math]::Min(260, $section.Length))
            $length = [Array]::IndexOf($bytes, [byte]0)
            if ($length -lt 1) { throw 'Malformed DLL name in the executable import table.' }
            $dll = [Text.Encoding]::ASCII.GetString($bytes, 0, $length)
            if ($dll -match '^(?:(?:vcruntime|msvcp|msvcr|concrt)\d[^.]*|ucrtbased)\.dll$') {
                throw "The executable imports $dll. Use scripts/build-release.ps1 to link the runtime statically."
            }
        }
        throw 'Malformed or missing executable import table.'
    } finally {
        $image.Dispose()
    }
}

function Test-EmbeddedBuildPaths([string] $Path, [string] $Repository) {
    # PE debug records and Rust source strings can be narrow or UTF-16. The package
    # cannot remove either from an existing executable while preserving its hash.
    $root = [regex]::Escape($Repository).Replace('\\', '[/\\]')
    $pattern = "(?i)(?:[A-Z]:[/\\](?:Users|Documents and Settings)[/\\]|$root[/\\])"
    $bytes = [IO.File]::ReadAllBytes($Path)
    $narrow = [Text.Encoding]::Latin1.GetString($bytes)
    if ($narrow -cmatch 'native-test\.png|quick-test\.png|smoke-(?:journal|resilience|ime|data-visual)-') {
        throw 'The selected binary includes visual-test hooks. Rebuild with the default features.'
    }
    if ([regex]::IsMatch($narrow, $pattern)) { return $true }
    $evenLength = $bytes.Length - ($bytes.Length % 2)
    if ([regex]::IsMatch([Text.Encoding]::Unicode.GetString($bytes, 0, $evenLength), $pattern)) { return $true }
    $oddLength = ($bytes.Length - 1) - (($bytes.Length - 1) % 2)
    return [regex]::IsMatch([Text.Encoding]::Unicode.GetString($bytes, 1, $oddLength), $pattern)
}

function Get-ArchiveSources([string] $Root) {
    $files = [Collections.Generic.Dictionary[string, string]]::new([StringComparer]::Ordinal)
    foreach ($file in (Get-ChildItem -LiteralPath $Root -File -Recurse -Force)) {
        if ($file.Attributes -band [IO.FileAttributes]::ReparsePoint) {
            throw 'Unexpected file link in the package staging directory.'
        }
        $relative = [IO.Path]::GetRelativePath($Root, $file.FullName).Replace('\', '/')
        if ($relative -cnotin @('ChronoFolio.exe', '使用说明.md', 'THIRD-PARTY-NOTICES.md') -and
            -not $relative.StartsWith('licenses/', [StringComparison]::Ordinal)) {
            throw "Unexpected file in package staging: $relative"
        }
        $files.Add("ChronoFolio/$relative", $file.FullName)
    }
    return ,$files
}

function Write-PortableZip([string] $Path, $Sources, [string[]] $Names) {
    $stream = [IO.File]::Open($Path, [IO.FileMode]::CreateNew)
    try {
        $zip = [IO.Compression.ZipArchive]::new($stream, [IO.Compression.ZipArchiveMode]::Create, $true, [Text.Encoding]::UTF8)
        try {
            $timestamp = [DateTimeOffset]::new(1980, 1, 1, 0, 0, 0, [TimeSpan]::Zero)
            foreach ($name in $Names) {
                $entry = $zip.CreateEntry($name, [IO.Compression.CompressionLevel]::Optimal)
                $entry.LastWriteTime = $timestamp
                $entry.ExternalAttributes = 0
                $inputFile = [IO.File]::OpenRead($Sources[$name])
                try {
                    $entryStream = $entry.Open()
                    try { $inputFile.CopyTo($entryStream) } finally { $entryStream.Dispose() }
                } finally {
                    $inputFile.Dispose()
                }
            }
        } finally {
            $zip.Dispose()
        }
    } finally {
        $stream.Dispose()
    }
}

function Assert-PortableZip([string] $Path, [string[]] $Names, [string] $ExecutableHash) {
    $zip = [IO.Compression.ZipFile]::Open($Path, [IO.Compression.ZipArchiveMode]::Read, [Text.Encoding]::UTF8)
    try {
        if ($zip.Entries.Count -ne $Names.Count) { throw 'The ZIP entry count does not match staging.' }
        for ($i = 0; $i -lt $Names.Count; $i++) {
            $entry = $zip.Entries[$i]
            if ($entry.FullName -cne $Names[$i] -or $entry.FullName -match '^ChronoFolio/data(?:/|$)' -or
                $entry.LastWriteTime.DateTime -ne [DateTime]::new(1980, 1, 1)) {
                throw 'The ZIP contains an unexpected file, order or timestamp.'
            }
        }
        foreach ($required in @('ChronoFolio/ChronoFolio.exe', 'ChronoFolio/使用说明.md', 'ChronoFolio/THIRD-PARTY-NOTICES.md')) {
            if ($null -eq $zip.GetEntry($required)) { throw "Missing package entry: $required" }
        }
        $entryStream = $zip.GetEntry('ChronoFolio/ChronoFolio.exe').Open()
        try {
            if ((Get-FileHash -InputStream $entryStream -Algorithm SHA256).Hash -cne $ExecutableHash) {
                throw 'The executable read from the ZIP differs from the input.'
            }
        } finally {
            $entryStream.Dispose()
        }
    } finally {
        $zip.Dispose()
    }
}

$repository = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$sourceExe = [IO.Path]::GetFullPath($Executable, $repository)
$sourceGuide = [IO.Path]::GetFullPath($Guide, $repository)
$output = [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetFullPath($OutputDirectory, $repository))
if (-not (Test-Path -LiteralPath $sourceExe -PathType Leaf)) { throw 'The release executable is missing. Build it before packaging.' }
if (-not (Test-Path -LiteralPath $sourceGuide -PathType Leaf)) { throw 'The usage guide is missing.' }
Assert-WindowsX64 $sourceExe
if (-not $Version) {
    $desktopManifest = [IO.File]::ReadAllText((Join-Path $repository 'crates/chronofolio-desktop/Cargo.toml'))
    $packageSection = [regex]::Match($desktopManifest, '(?m)^\[package\]\s*\r?\n([\s\S]*?)(?=^\[|\z)').Groups[1].Value
    $Version = [regex]::Match($packageSection, '(?m)^\s*version\s*=\s*"([^"]+)"').Groups[1].Value
}
if ($Version -cnotmatch '^\d+\.\d+\.\d+(?:-[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*)?(?:\+[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*)?$') {
    throw 'Version must be a semantic version usable in a package filename.'
}
$resource = (Get-Item -LiteralPath $sourceExe).VersionInfo
if ($resource.ProductName -cne 'ChronoFolio' -or $resource.FileVersion -cne $Version -or
    $resource.ProductVersion -cne $Version -or $resource.OriginalFilename -cne 'ChronoFolio.exe') {
    throw 'The Windows product name, version or original filename does not match the package.'
}

$containsPaths = Test-EmbeddedBuildPaths $sourceExe $repository
if ($containsPaths) {
    if (-not $AllowEmbeddedBuildPaths) {
        throw 'The executable contains local build paths. Supply a path-remapped release binary, or use -AllowEmbeddedBuildPaths for a local verification package only.'
    }
    Write-Warning 'This local verification package contains an executable with embedded build paths.'
}

$zipName = "ChronoFolio-$Version-windows-x64.zip"
$zipDestination = Join-Path $output $zipName
$checksumDestination = "$zipDestination.sha256"
if ((Test-Path -LiteralPath $zipDestination) -or (Test-Path -LiteralPath $checksumDestination)) {
    throw 'The ZIP or checksum already exists at the destination.'
}
$null = [IO.Directory]::CreateDirectory($output)
$stage = Join-Path $output ('.package-stage-' + [guid]::NewGuid().ToString('N'))
$bundle = Join-Path $stage 'ChronoFolio'
$null = [IO.Directory]::CreateDirectory($bundle)

try {
    $exeHash = (Get-FileHash -LiteralPath $sourceExe -Algorithm SHA256).Hash
    [IO.File]::Copy($sourceExe, (Join-Path $bundle 'ChronoFolio.exe'))
    $strictUtf8 = [Text.UTF8Encoding]::new($false, $true)
    $guideText = $strictUtf8.GetString([IO.File]::ReadAllBytes($sourceGuide)).TrimStart([char] 0xfeff)
    [IO.File]::WriteAllText((Join-Path $bundle '使用说明.md'), $guideText, $strictUtf8)
    Push-Location -LiteralPath $repository
    try {
        $missing = Write-ReleaseNotices $repository $bundle
    } finally {
        Pop-Location
    }

    $sources = Get-ArchiveSources $bundle
    [string[]] $names = $sources.Keys
    [array]::Sort($names, [StringComparer]::Ordinal)
    $stagedZip = Join-Path $stage $zipName
    $stagedChecksum = "$stagedZip.sha256"
    Write-PortableZip $stagedZip $sources $names
    Assert-PortableZip $stagedZip $names $exeHash
    $zipHash = (Get-FileHash -LiteralPath $stagedZip -Algorithm SHA256).Hash.ToLowerInvariant()
    [IO.File]::WriteAllText($stagedChecksum, "$zipHash  $zipName`n", $strictUtf8)

    [IO.File]::Move($stagedChecksum, $checksumDestination)
    try {
        [IO.File]::Move($stagedZip, $zipDestination)
    } catch {
        Remove-Item -LiteralPath $checksumDestination -ErrorAction SilentlyContinue
        throw
    }
    [pscustomobject] @{
        Archive = $zipDestination
        Checksum = $checksumDestination
        SHA256 = $zipHash
        ExecutableSHA256 = $exeHash.ToLowerInvariant()
        MissingNotices = $missing
        EmbeddedBuildPaths = $containsPaths
    }
} finally {
    $item = Get-Item -LiteralPath $stage -ErrorAction SilentlyContinue
    if ($null -ne $item) {
        $resolved = [IO.Path]::GetFullPath($item.FullName)
        if ([IO.Path]::GetDirectoryName($resolved) -ine $output -or
            -not $item.Name.StartsWith('.package-stage-', [StringComparison]::Ordinal) -or
            ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw 'The resolved staging directory is outside the expected output location.'
        }
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}
