# Internal helper for package.ps1. Cargo inputs are locked and read offline.
function Invoke-NoticeCommand([string] $Command, [string[]] $Arguments) {
    $PSNativeCommandUseErrorActionPreference = $false
    $application = (Get-Command -Name $Command -CommandType Application -TotalCount 1).Path
    $lines = @(& $application @Arguments)
    if ($LASTEXITCODE -ne 0) {
        throw "$Command failed while gathering release notices (exit $LASTEXITCODE)."
    }
    return $lines
}

function Get-ReleasePackages([string] $Manifest, [string] $Edges) {
    $arguments = @('tree', '--manifest-path', $Manifest, '--locked', '--offline',
        '--target', 'x86_64-pc-windows-msvc', '-p', 'chronofolio-desktop', '--edges', $Edges,
        '--prefix', 'none', '--color', 'never', '--format', '{p}')
    $set = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    foreach ($line in (Invoke-NoticeCommand cargo $arguments)) {
        if ($line -notmatch '^([A-Za-z0-9_-]+) v(\S+)(?:\s|$)') {
            throw 'Unexpected package in cargo tree output.'
        }
        $null = $set.Add("$($Matches[1]) $($Matches[2])")
    }
    return ,$set
}

function Get-CrateNoticeFiles($Package) {
    $crate = Split-Path -Parent $Package.manifest_path
    $files = [Collections.Generic.Dictionary[string, string]]::new([StringComparer]::OrdinalIgnoreCase)
    foreach ($file in (Get-ChildItem -LiteralPath $crate -File -Recurse)) {
        $relative = [IO.Path]::GetRelativePath($crate, $file.FullName).Replace('\', '/')
        if ($Package.name -eq 'libsqlite3-sys' -and $relative.StartsWith('sqlcipher/')) { continue }
        $textExtension = $file.Extension -in @('', '.txt', '.md', '.rst', '.html', '.htm', '.xml', '.mit', '.apache', '.bsd', '.isc', '.lesser')
        $noticeName = $file.Name -match '(^|[-_. ])(licen[sc]es?|copying|copyright|notice[s]?|unlicense|third[-_ ]party)([-_. ]|$)'
        $noticeDirectory = $relative -match '(^|/)(licen[sc]es|notices)/'
        if ($textExtension -and ($noticeName -or $noticeDirectory)) {
            if (-not ($file.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
                $files[$relative] = $file.FullName
            }
        }
    }
    # An explicit Cargo license-file may have a different name or extension.
    if ($Package.license_file) {
        $source = [IO.Path]::GetFullPath([string] $Package.license_file, $crate)
        $relative = [IO.Path]::GetRelativePath($crate, $source).Replace('\', '/')
        if ($relative.StartsWith('../') -or [IO.Path]::IsPathRooted($relative)) {
            throw "The declared license-file for $($Package.name) is outside its package."
        }
        $item = Get-Item -LiteralPath $source -ErrorAction SilentlyContinue
        if ($null -ne $item -and $item -is [IO.FileInfo] -and
            -not ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            $files[$relative] = $source
        }
    }
    return ,$files
}

function Copy-NoticeFile([string] $Source, [string] $Destination) {
    $null = [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($Destination))
    [IO.File]::Copy($Source, $Destination)
}

function Get-VendoredNotices([string] $Directory) {
    $records = Get-Content -LiteralPath (Join-Path $Directory 'provenance.json') -Raw -Encoding utf8 | ConvertFrom-Json
    $index = @{}
    foreach ($record in $records) {
        foreach ($key in $record.packages) {
            if ($index.ContainsKey($key)) { throw "Duplicate vendored notice record for $key." }
            $index[$key] = $record
        }
    }
    return $index
}

function Copy-VendoredNotices($Package, $Record, [string] $Directory, [string] $Destination) {
    $crate = Split-Path -Parent $Package.manifest_path
    $vcs = Get-Content -LiteralPath (Join-Path $crate '.cargo_vcs_info.json') -Raw -Encoding utf8 | ConvertFrom-Json
    if ($Record.revision -cnotmatch '^[0-9a-f]{40}$' -or $vcs.git.sha1 -cne $Record.revision) {
        throw "The vendored notice revision for $($Package.name) $($Package.version) does not match the published crate."
    }
    if (@($Record.files).Count -eq 0) { throw "Empty vendored notice record for $($Package.name)." }

    $lines = [Collections.Generic.List[string]]::new()
    $lines.Add("# $($Package.name) $($Package.version)")
    $lines.Add('')
    $lines.Add(('Cargo package revision `{0}`.' -f $Record.revision))
    $lines.Add("[Package source at the recorded revision]($($Record.source))")
    if ($Record.PSObject.Properties['note'] -and $Record.note) {
        $lines.Add('')
        $lines.Add($Record.note)
    }
    $lines.Add('')
    foreach ($file in $Record.files) {
        if ($file.path -cnotmatch '^(?:[A-Za-z0-9_-]+(?:\.[A-Za-z0-9_-]+)*/)+[A-Za-z0-9_-]+(?:\.[A-Za-z0-9_-]+)*$') {
            throw "Invalid vendored notice path for $($Package.name)."
        }
        $source = Join-Path $Directory $file.path
        $hash = (Get-FileHash -LiteralPath $source -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($hash -cne $file.sha256) { throw "Vendored notice checksum mismatch for $($Package.name)." }
        $name = [IO.Path]::GetFileName($source)
        Copy-NoticeFile $source (Join-Path $Destination $name)
        $lines.Add(('- [{0}]({0}) · [Source]({1}) · SHA-256 `{2}`' -f $name, $file.url, $hash))
    }
    $lines.Add('')
    [IO.File]::WriteAllText((Join-Path $Destination 'SOURCES.md'), ($lines -join "`n"))
}

function Get-NoticeLabel([string] $Label) {
    return ($Label -replace '[\r\n]+', ' ' -replace '\|', '\|').Trim()
}

function Write-ReleaseNotices([string] $Repository, [string] $Destination) {
    $manifest = Join-Path $Repository 'Cargo.toml'
    $arguments = @('metadata', '--manifest-path', $manifest, '--locked', '--offline',
        '--filter-platform', 'x86_64-pc-windows-msvc', '--format-version', '1')
    $metadata = ((Invoke-NoticeCommand cargo $arguments) -join "`n") | ConvertFrom-Json
    $runtime = Get-ReleasePackages $manifest 'normal,no-proc-macro'
    $release = Get-ReleasePackages $manifest 'normal,build'
    $vendoredDirectory = Join-Path $Repository 'licenses/third-party'
    $vendored = Get-VendoredNotices $vendoredDirectory
    $packages = @{}
    foreach ($package in $metadata.packages) {
        $key = "$($package.name) $($package.version)"
        if ($release.Contains($key)) {
            if ($packages.ContainsKey($key)) { throw "Ambiguous Cargo package source for $key." }
            $packages[$key] = $package
        }
    }

    $lines = [Collections.Generic.List[string]]::new()
    $missing = [Collections.Generic.List[string]]::new()
    $lines.Add('# 第三方许可与署名')
    $lines.Add('')
    $lines.Add('此清单基于锁定的 `Cargo.lock`、默认特性与 `x86_64-pc-windows-msvc` 目标。运行依赖来自 Cargo 的普通边。生成代码及构建依赖来自相同目标的构建图。构建图中的包可能仅在编译时使用。')
    $lockHash = (Get-FileHash -LiteralPath (Join-Path $Repository 'Cargo.lock') -Algorithm SHA256).Hash.ToLowerInvariant()
    $lines.Add(('`Cargo.lock` SHA-256 `{0}`。' -f $lockHash))
    $lines.Add('')
    $lines.Add('可用许可文件原样收录于 `licenses/`。清单保留 Cargo 声明的许可表达式及上游提供的许可选项。')
    $lines.Add('')
    $lines.Add('## 内嵌素材')
    $lines.Add('')
    $lucide = Join-Path $Repository 'crates/chronofolio-desktop/assets/LICENSE-Lucide'
    Copy-NoticeFile $lucide (Join-Path $Destination 'licenses/assets/LICENSE-Lucide')
    $lines.Add('- Lucide 图标及衍生的 Feather 图标。见 [ISC 与 MIT 许可及版权声明](licenses/assets/LICENSE-Lucide)。')
    $lines.Add('- Ely 的字体、图标与语言表。对应的上游许可文件随 `ely-core` 收录。')
    $lines.Add('- `lake.jpg` 为本项目使用 OpenAI 图像生成工具新生成的湖景插画，随项目采用 MIT 许可。')
    $lines.Add('')
    Copy-NoticeFile (Join-Path $Repository 'LICENSE') (Join-Path $Destination 'licenses/ChronoFolio/LICENSE')
    $lines.Add('ChronoFolio 原创代码与文档采用 [MIT 许可](licenses/ChronoFolio/LICENSE)。第三方内容沿用上游许可。')

    $lines.Add('')
    $lines.Add('## Rust 标准库')
    $lines.Add('')
    $rust = [string] (Invoke-NoticeCommand rustc @('--print', 'sysroot') | Select-Object -First 1)
    $rustDocs = Join-Path $rust 'share/doc/rust'
    $rustCopyright = Join-Path $rustDocs 'COPYRIGHT-library.html'
    $rustLicenses = Join-Path $rustDocs 'licenses'
    $rustVersion = (Invoke-NoticeCommand rustc @('--version')) -join ' '
    if ((Test-Path -LiteralPath $rustCopyright -PathType Leaf) -and
        (Test-Path -LiteralPath $rustLicenses -PathType Container)) {
        Copy-NoticeFile $rustCopyright (Join-Path $Destination 'licenses/rust/COPYRIGHT-library.html')
        foreach ($file in (Get-ChildItem -LiteralPath $rustLicenses -File)) {
            Copy-NoticeFile $file.FullName (Join-Path $Destination "licenses/rust/licenses/$($file.Name)")
        }
        $lines.Add("本地打包工具链 $rustVersion · [标准库版权与许可声明](licenses/rust/COPYRIGHT-library.html)")
    } else {
        $lines.Add("$rustVersion · 本地工具链缺少标准库版权文档或许可目录。")
        $missing.Add('Rust 标准库许可文件')
    }

    $lines.Add('')
    $lines.Add('## Cargo 依赖')
    $lines.Add('')
    $lines.Add('| 包及版本 | 用途 | 声明许可 | 许可文件 |')
    $lines.Add('| --- | --- | --- | --- |')
    [string[]] $keys = $release
    [array]::Sort($keys, [StringComparer]::Ordinal)
    foreach ($key in $keys) {
        $package = $packages[$key]
        if ($null -eq $package) { throw "Cargo metadata is missing $key." }
        if ($package.id -cin $metadata.workspace_members) { continue }
        $folder = "licenses/crates/$($package.name)-$($package.version)"
        $files = Get-CrateNoticeFiles $package
        foreach ($relative in $files.Keys) {
            Copy-NoticeFile $files[$relative] (Join-Path $Destination "$folder/$relative")
        }
        if ($package.name -eq 'libsqlite3-sys') {
            $sqliteSource = Join-Path (Split-Path -Parent $package.manifest_path) 'sqlite3/sqlite3.c'
            $sqliteLines = @(Get-Content -LiteralPath $sqliteSource -TotalCount 55)
            $start = [array]::FindIndex([string[]] $sqliteLines, [Predicate[string]] { param($line) $line -like '** The author disclaims copyright*' })
            if ($start -lt 0) { throw 'Bundled SQLite copyright notice was not found.' }
            $sqliteText = $sqliteLines[$start..($start + 6)] -join "`n"
            $sqliteNotice = Join-Path $Destination "$folder/SQLITE-SOURCE-NOTICE.txt"
            [IO.File]::WriteAllText($sqliteNotice, "SQLite · 摘自上游 sqlite3.c`n`n$sqliteText`n")
        }
        $license = if ($package.license) { Get-NoticeLabel $package.license } elseif ($package.license_file) { '见 Cargo 声明文件' } else { '缺少声明' }
        $hasNotices = $files.Count -gt 0
        $collection = if ($hasNotices) {
            "[许可文件]($folder/)"
        } elseif ($vendored.ContainsKey($key)) {
            Copy-VendoredNotices $package $vendored[$key] $vendoredDirectory (Join-Path $Destination "$folder/upstream")
            $hasNotices = $true
            "[补充许可与来源]($folder/upstream/SOURCES.md)"
        } else {
            '本地未找到'
        }
        if ((-not $package.license -and -not $package.license_file) -or -not $hasNotices) { $missing.Add($key) }
        $role = if ($runtime.Contains($key)) { '普通依赖' } else { '构建或宏依赖' }
        $lines.Add("| $key | $role | $license | $collection |")
    }
    $lines.Add('')
    if ($missing.Count) {
        $lines.Add('## 待补充的许可信息')
        $lines.Add('')
        foreach ($item in $missing) { $lines.Add("- $item") }
        Write-Warning "存在 $($missing.Count) 项待补充许可信息，详见 THIRD-PARTY-NOTICES.md。"
    }
    $lines.Add('')
    [IO.File]::WriteAllText((Join-Path $Destination 'THIRD-PARTY-NOTICES.md'), ($lines -join "`n"))
    return $missing.Count
}
