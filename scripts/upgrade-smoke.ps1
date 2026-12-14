#Requires -Version 7.2
# Only the two binaries are read from the caller. Generate all journals from scratch.
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $PreviousExecutable,
    [string] $Executable = (Join-Path $PSScriptRoot '../target/x86_64-pc-windows-msvc/release/ChronoFolio.exe')
)
$ErrorActionPreference = 'Stop'
$target = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../target')).Path
if ((Get-Item -LiteralPath $target).Attributes -band [IO.FileAttributes]::ReparsePoint) {
    throw 'Test folder must be an ordinary directory'
}
$old = (Resolve-Path -LiteralPath $PreviousExecutable).Path
$current = (Resolve-Path -LiteralPath $Executable).Path
$oldHash = (Get-FileHash -LiteralPath $old).Hash
$currentHash = (Get-FileHash -LiteralPath $current).Hash
if ($oldHash -ceq $currentHash) { throw 'An upgrade requires two different builds' }
$root = New-Item -ItemType Directory -Path (Join-Path $target ('smoke-upgrade-' + [guid]::NewGuid().ToString('N')))
$folder = (New-Item -ItemType Directory -Path (Join-Path $root.FullName '旧版样例')).FullName
$exe = Join-Path $folder 'ChronoFolio.exe'
Copy-Item -LiteralPath $old -Destination $exe
$data = New-Item -ItemType Directory -Path (Join-Path $folder 'data')
. (Join-Path $PSScriptRoot 'window-tools.ps1')
$quickTitle = '快速记录 · ChronoFolio'
$today = [DateTime]::Today.ToString('yyyy/MM/dd', [Globalization.CultureInfo]::InvariantCulture)
$day = Join-Path $data.FullName "entries/$today"
$daily = Join-Path $day 'daily.md'
$asset = [IO.Directory]::CreateDirectory((Join-Path $day 'assets'))
$templates = [IO.Directory]::CreateDirectory((Join-Path $data.FullName 'templates'))
[IO.File]::WriteAllText((Join-Path $data.FullName 'draft.md'), "旧稿`r`n末行")
[IO.File]::WriteAllText((Join-Path $asset.FullName '附件 样例.txt'), '湖边步道')
[IO.File]::WriteAllText((Join-Path $templates.FullName '晨间.md'), '# {{date}} 计划')
[IO.File]::WriteAllText((Join-Path $day 'day.toml'), "mood = 4 # 保留注释`r`n")
Invoke-JournalWindow -Title 'ChronoFolio · 日有页' -Scenario {
    Send-JournalText '原来的主日记'
    Send-JournalKey 0x76 # F7, saved favorite
    Send-JournalKey 0x71 # F2, independent entry
    Send-JournalText '晨间散步'
    $quick = Open-QuickWindow
    Send-JournalText '路边的桂花' $quick
    Send-JournalKey 0x74 $quick
}
$original = [IO.File]::ReadAllText($daily)
$bodies = @(Get-IndependentEntries $day | ForEach-Object { (Read-Journal $_.FullName).Body })
if ((Read-Journal $daily).Body -cne '原来的主日记' -or (Read-Journal $daily).FrontMatter -cnotmatch 'favorite: true' -or
    $bodies.Count -ne 2 -or '晨间散步' -cnotin $bodies -or '路边的桂花' -cnotin $bodies) {
    throw 'Previous build failed to create the migration fixture'
}
$files = @{}
foreach ($item in Get-ChildItem -LiteralPath $data.FullName -Recurse -File -Force) {
    if ($item.Extension -notin '.md','.toml','.txt') { continue }
    $files[[IO.Path]::GetRelativePath($data.FullName, $item.FullName)] = (Get-FileHash -LiteralPath $item.FullName).Hash
}
function Assert-OriginalFiles([string] $Base) {
    foreach ($key in $files.Keys) {
        if ((Get-FileHash -LiteralPath (Join-Path $Base $key)).Hash -cne $files[$key]) { throw "Changed during upgrade: $key" }
    }
}

# Copy the synthetic workspace to a new location with spaces and Unicode.
$folder = (New-Item -ItemType Directory -Path (Join-Path $root.FullName '新位置 · 湖边 🌳')).FullName
$exe = Join-Path $folder 'ChronoFolio.exe'
Copy-Item -LiteralPath $current -Destination $exe
$newData = Join-Path $folder 'data'
Copy-Item -LiteralPath $data.FullName -Destination $newData -Recurse
$newDaily = Join-Path $newData "entries/$today/daily.md"
Invoke-JournalWindow {
    Assert-OriginalFiles $newData
    # The second instance must display a read-only startup error. It must
    # neither create a quick window nor save input into the owner's data.
    & {
        $folder = (New-Item -ItemType Directory -Path (Join-Path $root.FullName 'second-instance')).FullName
        Invoke-JournalWindow {
            Send-JournalText '不允许写入'
            Send-JournalKey 0x7b
            if (@(Get-JournalWindows $p $quickTitle).Count) { throw 'Second instance accepted Quick Capture' }
        }
    }
    Assert-OriginalFiles $newData
    Send-JournalText ' · 升级后续写'
}
if ([IO.File]::ReadAllText($newDaily) -cne ($original+' · 升级后续写')) { throw 'Upgraded application rewrote metadata or lost text' }
$relativeDaily = [IO.Path]::GetRelativePath($data.FullName, $daily)
$oldDailyHash = $files[$relativeDaily]
$files[$relativeDaily] = (Get-FileHash -LiteralPath $newDaily).Hash
Invoke-JournalWindow {
    Assert-OriginalFiles $newData
    if (!(Test-Path -LiteralPath (Join-Path $newData '.chronofolio/index.sqlite') -PathType Leaf)) { throw 'Index missing on restart' }
}
Assert-OriginalFiles $newData
$files[$relativeDaily] = $oldDailyHash
Assert-OriginalFiles $data.FullName
if ([IO.File]::ReadAllText($daily) -cne $original -or (Get-FileHash -LiteralPath $exe).Hash -cne $currentHash) {
    throw 'Unexpected change to the previous workspace or executable'
}
Write-Output "PASS: upgraded $($files.Count) fixture files, Unicode path, session lock, exact YAML and original bytes, restart and index"
Write-Output "Previous: $oldHash"
Write-Output "Current:  $currentHash"
