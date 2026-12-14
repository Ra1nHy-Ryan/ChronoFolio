# Use only staged copies and windows owned by the isolated test process.
param(
    [string] $Executable = (Join-Path $PSScriptRoot '../target/debug/ChronoFolio.exe'),
    [switch] $Screenshot
)

$ErrorActionPreference = 'Stop'
$target = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../target'))
$targetInfo = [IO.Directory]::CreateDirectory($target)
if ($targetInfo.Attributes -band [IO.FileAttributes]::ReparsePoint) {
    throw "The smoke target directory must be local: $target"
}
if (!(Test-Path -LiteralPath $Executable -PathType Leaf)) { throw "Executable not found: $Executable" }
$sourceExecutable = (Resolve-Path -LiteralPath $Executable).ProviderPath
$culture = [Globalization.CultureInfo]::InvariantCulture
$today = [DateTime]::Today
$relativeDay = $today.ToString('yyyy/MM/dd', $culture)
$isoDate = $today.ToString('yyyy-MM-dd', $culture)
$mainTitle = 'ChronoFolio · 日有页'
$dailyHeader = "---`ntime: '10:15'`nnotebook: 'default'`ntags: [恢复测试]`nfavorite: true`n---`n"
$dailyBody = "# 工作区样例`n`n- [ ] 核对来源`n`n[本地附件](assets/sample.txt) · [外部网址](https://example.com/)`n`n原文结束"
$assetContents = '合成附件内容'
$dailyMetadata = "mood = 4 # 保留属性`n"

. (Join-Path $PSScriptRoot 'window-tools.ps1')

function New-DataFixture([string] $Label, [switch] $DailyBackup, [switch] $Empty) {
    $directory = Join-Path $target ("smoke-data-$Label-" + [guid]::NewGuid().ToString('N'))
    $null = New-Item -ItemType Directory -Path $directory
    $binary = Join-Path $directory 'ChronoFolio.exe'
    Copy-Item -LiteralPath $sourceExecutable -Destination $binary
    $workspace = New-Item -ItemType Directory -Path (Join-Path $directory 'data')
    $config = New-Item -ItemType Directory -Path (Join-Path $workspace.FullName '.chronofolio')
    $day = Join-Path $workspace.FullName "entries/$relativeDay"
    $enabled = if ($DailyBackup) { 'true' } else { 'false' }
    [IO.File]::WriteAllText((Join-Path $config.FullName 'settings.toml'),
        "hotkey_enabled = false`nautosave_ms = 0`ndaily_backup = $enabled`n")
    if (!$Empty) {
        $null = [IO.Directory]::CreateDirectory((Join-Path $day 'assets'))
        [IO.File]::WriteAllText((Join-Path $day 'daily.md'), $dailyHeader + $dailyBody)
        [IO.File]::WriteAllText((Join-Path $day 'day.toml'), $dailyMetadata)
        [IO.File]::WriteAllText((Join-Path $day 'assets/sample.txt'), $assetContents)
    }
    [pscustomobject]@{
        Folder = $directory
        Exe = $binary
        Data = $workspace
        Config = $config.FullName
        Day = $day
    }
}

function Wait-DataCondition([string] $Description, [scriptblock] $Condition) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        if (& $Condition) { return }
        Start-Sleep -Milliseconds 120
    } while ($timer.Elapsed.TotalSeconds -lt 12)
    throw "Timed out waiting for $Description"
}

function Get-StartupArchives {
    $archives = Join-Path $data.FullName 'backups'
    if (Test-Path -LiteralPath $archives -PathType Container) {
        Get-ChildItem -LiteralPath $archives -Filter 'backup-*.zip' -File
    }
}

function Get-RecoveryFiles {
    $recovery = Join-Path $fixture.Config 'recovery'
    if (Test-Path -LiteralPath $recovery -PathType Container) {
        Get-ChildItem -LiteralPath $recovery -Filter '*.json' -File
    }
}

function Wait-Checkpoint([string] $Expected) {
    Wait-DataCondition 'an exact rolling recovery checkpoint' {
        $files = @(Get-RecoveryFiles)
        if ($files.Count -ne 1) { return $false }
        $draft = [IO.File]::ReadAllText($files[0].FullName) | ConvertFrom-Json
        $draft.body -ceq $Expected -and $draft.date -ceq $isoDate -and $draft.name -ceq 'daily.md'
    }
}

function Assert-Daily([string] $Expected) {
    $daily = Join-Path $fixture.Day 'daily.md'
    if ([IO.File]::ReadAllText($daily) -cne ($dailyHeader + $Expected) -or
        [IO.File]::ReadAllText((Join-Path $fixture.Day 'day.toml')) -cne $dailyMetadata -or
        [IO.File]::ReadAllText((Join-Path $fixture.Day 'assets/sample.txt')) -cne $assetContents) {
        throw "Original entry, day properties or asset changed: $($fixture.Day)"
    }
}

function Assert-BackupArchive([string] $Path) {
    $archive = [IO.Compression.ZipFile]::OpenRead($Path)
    try {
        if (!$archive.GetEntry('manifest.json') -or
            !$archive.GetEntry("data/.chronofolio/settings.toml") -or
            !$archive.GetEntry("data/entries/$relativeDay/assets/sample.txt")) {
            throw "Backup missing manifest, settings or asset: $Path"
        }
        $entry = $archive.GetEntry("data/entries/$relativeDay/daily.md")
        if (!$entry) { throw "Backup missing the original daily journal: $Path" }
        $reader = [IO.StreamReader]::new($entry.Open())
        try {
            if ($reader.ReadToEnd() -cne ($dailyHeader + $dailyBody)) {
                throw "Backup changed the original journal: $Path"
            }
        } finally { $reader.Dispose() }
    } finally { $archive.Dispose() }
}

$fixture = New-DataFixture 'startup' -DailyBackup
$folder = $fixture.Folder
$exe = $fixture.Exe
$data = $fixture.Data
$closedBody = $dailyBody + ' · 正常关闭前草稿'
Invoke-JournalWindow {
    Wait-DataCondition 'the startup backup ZIP' { @(Get-StartupArchives).Count -eq 1 }
    Send-JournalText ' · 正常关闭前草稿'
    Wait-Checkpoint $closedBody
    Assert-Daily $dailyBody
}
Assert-Daily $closedBody
if (@(Get-RecoveryFiles).Count) { throw 'Normal close left a committed recovery checkpoint' }
$firstArchives = @(Get-StartupArchives)
if ($firstArchives.Count -ne 1) { throw 'First startup did not create exactly one backup' }
Assert-BackupArchive $firstArchives[0].FullName
$firstHash = (Get-FileHash -LiteralPath $firstArchives[0].FullName).Hash
Invoke-JournalWindow {
    Assert-Daily $closedBody
    Start-Sleep -Milliseconds 1100
}
$reopenedArchives = @(Get-StartupArchives)
if ($reopenedArchives.Count -ne 1 -or $reopenedArchives[0].Name -cne $firstArchives[0].Name -or
    (Get-FileHash -LiteralPath $reopenedArchives[0].FullName).Hash -cne $firstHash -or
    @(Get-RecoveryFiles).Count) {
    throw 'Restart duplicated or rewrote the daily ZIP, or left a recovery checkpoint'
}
Write-Output "PASS: $folder (opt-in startup ZIP, same-day dedup, manual draft checkpoint, normal-close cleanup)"
$quickTitle = '快速记录 · ChronoFolio'
[IO.File]::WriteAllText((Join-Path $fixture.Config 'settings.toml'), "quick_recovery = true`nautosave_ms = 0`n")
Invoke-JournalWindow {
    $quick = Open-QuickWindow
    Send-JournalText '临时随手记' $quick
    Wait-DataCondition 'a separate quick recovery snapshot' {
        $items = @(Get-RecoveryFiles)
        if ($items.Count -ne 1) { return $false }
        $draft = [IO.File]::ReadAllText($items[0].FullName) | ConvertFrom-Json
        $draft.body -ceq '临时随手记' -and $draft.name -match '^[0-9]{6}-[a-f0-9-]+\.md$'
    }
    if (@(Get-IndependentEntries $fixture.Day).Count) {throw 'A recovery snapshot prematurely created a quick entry'}
    Send-JournalKey 0x1b $quick
    Send-JournalKey 0x1b $quick
    Wait-DataCondition 'discarding an opted-in quick draft without a leftover snapshot' { @(Get-RecoveryFiles).Count -eq 0 }
    $quick = Open-QuickWindow
    Send-JournalText '最终随手记' $quick
    Wait-DataCondition 'the next quick checkpoint' { @(Get-RecoveryFiles).Count -eq 1 }
    Send-JournalKey 0x74 $quick
    Wait-DataCondition 'exactly one submitted record without a recovery duplicate' {
        @(Get-RecoveryFiles).Count -eq 0 -and @(Get-IndependentEntries $fixture.Day).Count -eq 1
    }
    Assert-Daily $closedBody
}
Write-Output 'PASS: explicit quick recovery setting, confirmed discard, submitted copy, clean shutdown'
# A prefilled template is initially safe to cancel. After an explicit failed
# submit it must be recoverable even if the user never typed a character.
$fixture = New-DataFixture 'quick-retry' -Empty
$folder = $fixture.Folder
$exe = $fixture.Exe
$data = $fixture.Data
$prefill = "未改动的快窗模板 · {{date}}"
$expected = "未改动的快窗模板 · $isoDate"
$templates = [IO.Directory]::CreateDirectory((Join-Path $data.FullName 'templates'))
[IO.File]::WriteAllText((Join-Path $templates.FullName '复盘.md'), $prefill)
[IO.File]::WriteAllText((Join-Path $fixture.Config 'settings.toml'), "quick_recovery = true`nautosave_ms = 0`n")
[IO.File]::WriteAllText((Join-Path $fixture.Config 'notebooks.toml'), @'
[[notebooks]]
id = "default"
name = "默认日志本"
archived = false
default_template = "复盘"
'@)
Invoke-JournalWindow {
    $quick = Open-QuickWindow
    Start-Sleep -Milliseconds 400
    if (@(Get-RecoveryFiles).Count) {throw 'Untouched template was classified as an edited draft'}
    $null = [IO.Directory]::CreateDirectory((Split-Path -Parent $fixture.Day))
    $block = New-Item -Path $fixture.Day -ItemType File
    Send-JournalKey 0x74 $quick
    Wait-DataCondition 'a checkpoint for a failed template-only submit' {
        $items = @(Get-RecoveryFiles)
        $items.Count -eq 1 -and ([IO.File]::ReadAllText($items[0].FullName) | ConvertFrom-Json).body -ceq $expected
    }
    Move-Item -LiteralPath $block.FullName -Destination (Join-Path $folder 'fixture-blocker')
    $snapshot = @(Get-RecoveryFiles)[0].FullName
    $closed = [IO.Path]::ChangeExtension($snapshot, '.closed')
    $digest = (Get-FileHash -LiteralPath $snapshot).Hash.ToLowerInvariant()
    $reader = [IO.File]::Open($snapshot, 'Open', 'Read', 'Read')
    try {
        Send-JournalKey 0x74 $quick
        Wait-DataCondition 'committed record and exact cleanup digest while the snapshot is locked' {
            $saved = @(Get-IndependentEntries $fixture.Day)
            $saved.Count -eq 1 -and (Read-Journal $saved[0].FullName).Body -ceq $expected -and
                (Test-Path -LiteralPath $closed) -and [IO.File]::ReadAllText($closed) -ceq $digest
        }
    } finally {
        $reader.Dispose()
    }
}
Invoke-JournalWindow {
    $snapshots = Join-Path $fixture.Config 'recovery'
    if (@(Get-ChildItem -LiteralPath $snapshots -File).Count -or @(Get-IndependentEntries $fixture.Day).Count -ne 1) {
        throw 'Deferred cleanup on restart failed or duplicated the already-saved quick note'
    }
}
Write-Output 'PASS: checkpoint failed template-only submit, retry under read sharing, clean up on restart'
if (!$Screenshot) { return }

function Invoke-IsolatedCrash([string] $Suffix) {
    $launch = @{
        FilePath = $exe
        WorkingDirectory = $target
        WindowStyle = 'Hidden'
        PassThru = $true
        RedirectStandardError = (Join-Path $folder 'crash-stderr.txt')
    }
    $crash = Start-Process @launch
    try {
        Wait-DataCondition 'the isolated crash fixture window' {
            @(Get-JournalWindows $crash $mainTitle).Count -eq 1
        }
        $handle = Get-JournalWindows $crash $mainTitle | Select-Object -First 1
        Start-Sleep -Milliseconds 500
        Send-JournalText $Suffix $handle
        Wait-Checkpoint ($dailyBody + $Suffix)
        Assert-Daily $dailyBody
        if (@(Get-IndependentEntries $fixture.Day).Count) { throw 'Uncommitted draft created an entry' }
        # Crash only the exact process object started for this fixture, after its checkpoint reaches disk.
        $crash.Kill()
        if (!$crash.WaitForExit(5000)) { throw 'The isolated process did not exit after termination' }
    } finally {
        if (!$crash.HasExited) {
            $crash.Kill()
            $null = $crash.WaitForExit(5000)
        }
        $crash.Dispose()
    }
}

function Send-DataCommand([string] $Command) {
    [IO.File]::WriteAllText((Join-Path $folder 'data-smoke-command.txt'), $Command)
    Send-JournalKey 0x85 # F22 exercises the Data page's existing action.
}

function Read-DataStatus {
    Send-JournalKey 0x86 # F23 reports only from an isolated Data page.
    $path = Join-Path $folder 'data-smoke-status.txt'
    $status = @{}
    if (Test-Path -LiteralPath $path -PathType Leaf) {
        foreach ($line in [IO.File]::ReadAllLines($path)) {
            $pair = $line -split '=', 2
            if ($pair.Count -eq 2) { $status[$pair[0]] = $pair[1] }
        }
    }
    $status
}

function Wait-DataStatus([string] $Command, [string] $Key, [string] $Pattern) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        $status = Read-DataStatus
        if ($status.command -cne $Command) { continue }
        if ($status.issue) { throw "$Command failed: $($status.issue)" }
        if ($status.busy -ceq 'false' -and $status[$Key] -cmatch $Pattern) { return $status }
    } while ($timer.Elapsed.TotalSeconds -lt 12)
    throw "Data action $Command did not report $Key matching $Pattern"
}

$fixture = New-DataFixture 'visual'
$folder = $fixture.Folder
$exe = $fixture.Exe
$data = $fixture.Data
$crashSuffix = ' · 意外关闭前未提交草稿'
$recoveredBody = $dailyBody + $crashSuffix
Invoke-IsolatedCrash $crashSuffix
Assert-Daily $dailyBody
if (@(Get-RecoveryFiles).Count -ne 1) { throw 'Abrupt exit failed to leave one checkpoint' }

Invoke-JournalWindow {
    Send-JournalKey 0x84 # F21 dispatches Ctrl+Shift+B.
    Send-DataCommand 'recovery'
    $null = Wait-DataStatus 'recovery' 'recoveries' '^1$'
    Save-JournalScreenshot 'data-recovery-test.png'
    Send-DataCommand 'recover-copy'
    Wait-DataCondition 'the recovered copy and removed snapshot' {
        @(Get-RecoveryFiles).Count -eq 0 -and @(Get-IndependentEntries $fixture.Day).Count -eq 1
    }
    $copy = @(Get-IndependentEntries $fixture.Day)[0]
    $recovered = Read-Journal $copy.FullName
    if ($recovered.Body -cne $recoveredBody -or $recovered.FrontMatter -cnotmatch 'favorite: true' -or
        $recovered.FrontMatter -cnotmatch '恢复测试') {
        throw 'Recovery did not write the exact draft and original classification as a separate entry'
    }
    $copyHash = (Get-FileHash -LiteralPath $copy.FullName).Hash
    Assert-Daily $dailyBody

    Send-JournalKey 0x84
    Send-DataCommand 'archives'
    $null = Wait-DataStatus 'archives' 'busy' '^false$'
    Send-DataCommand 'backup'
    $backup = Wait-DataStatus 'backup' 'result' '已创建并校验 ZIP'
    Assert-BackupArchive $backup.output
    Send-DataCommand 'verify'
    $verified = Wait-DataStatus 'verify' 'result' 'SHA-256 校验通过'
    if ($verified.output -cne $backup.output) { throw 'Verify did not report the created ZIP' }
    Save-JournalScreenshot 'data-backups-test.png'
    Send-DataCommand 'restore'
    $restored = Wait-DataStatus 'restore' 'result' '恢复到新的 data 目录'
    $restoredDay = Join-Path $restored.output "entries/$relativeDay"
    if ([IO.File]::ReadAllText((Join-Path $restoredDay 'daily.md')) -cne ($dailyHeader + $dailyBody) -or
        (Get-FileHash -LiteralPath (Join-Path $restoredDay $copy.Name)).Hash -cne $copyHash -or
        [IO.File]::ReadAllText((Join-Path $restoredDay 'assets/sample.txt')) -cne $assetContents) {
        throw 'Backup restore did not reproduce the original sources in its fresh directory'
    }
    Assert-Daily $dailyBody

    Send-DataCommand 'markdown'
    $markdown = Wait-DataStatus 'markdown' 'result' '已导出 2 篇日志'
    $exportedDay = Join-Path $markdown.output "entries/$relativeDay"
    if ([IO.File]::ReadAllText((Join-Path $exportedDay 'daily.md')) -cne ($dailyHeader + $dailyBody) -or
        [IO.File]::ReadAllText((Join-Path $exportedDay 'day.toml')) -cne $dailyMetadata -or
        [IO.File]::ReadAllText((Join-Path $exportedDay 'assets/sample.txt')) -cne $assetContents -or
        (Get-FileHash -LiteralPath (Join-Path $exportedDay $copy.Name)).Hash -cne $copyHash) {
        throw 'Markdown export did not retain original Markdown, metadata, and attachment bytes'
    }
    Send-DataCommand 'html'
    $html = Wait-DataStatus 'html' 'result' '已导出 2 篇日志'
    $document = [IO.File]::ReadAllText((Join-Path $html.output 'index.html'))
    if ($document -cnotmatch '工作区样例' -or $document -cnotmatch '意外关闭前未提交草稿' -or
        $document -cnotmatch 'Content-Security-Policy' -or $document -cmatch 'href="https?://' -or
        [IO.File]::ReadAllText((Join-Path $html.output "entries/$relativeDay/assets/sample.txt")) -cne $assetContents) {
        throw 'HTML export omitted the recovered draft or local attachment, or kept an active remote link'
    }

    Send-DataCommand 'trash-area'
    $null = Wait-DataStatus 'trash-area' 'trash' '^0$'
    Send-DataCommand 'trash-confirm'
    $null = Wait-DataStatus 'trash-confirm' 'confirm_trash' '^true$'
    if (!(Test-Path -LiteralPath $copy.FullName -PathType Leaf)) { throw 'Trash prompt moved the file before confirmation' }
    Send-DataCommand 'trash'
    $null = Wait-DataStatus 'trash' 'trash' '^1$'
    if (Test-Path -LiteralPath $copy.FullName) { throw 'Confirmed trash left the selected file at its live path' }
    Assert-Daily $dailyBody
    Save-JournalScreenshot 'data-trash-test.png'
    # Restoring another note on this day must retain both focus and classification
    # of a blank, not-yet-persisted independent row.
    Send-JournalKey 0x1B
    Send-JournalKey 0x71 # F2
    Send-JournalKey 0x76 # F7 stages a star without writing an empty note.
    Send-JournalKey 0x84
    Send-DataCommand 'trash-area'
    $null = Wait-DataStatus 'trash-area' 'trash' '^1$'
    Send-DataCommand 'restore-trash'
    $null = Wait-DataStatus 'restore-trash' 'result' '已恢复原始文件'
    if ((Get-FileHash -LiteralPath $copy.FullName).Hash -cne $copyHash) { throw 'Trash restore changed the recovered copy' }

    Send-DataCommand 'archives'
    $null = Wait-DataStatus 'archives' 'busy' '^false$'
    Send-DataCommand 'rebuild'
    $rebuilt = Wait-DataStatus 'rebuild' 'result' '索引已重建，包含 2 篇日志和 2 项任务'
    $index = Join-Path $fixture.Config 'index.sqlite'
    if ($rebuilt.entries -cne '2' -or $rebuilt.tasks -cne '2' -or
        !(Test-Path -LiteralPath $index -PathType Leaf) -or (Get-Item -LiteralPath $index).Length -le 0) {
        throw 'Rebuild did not publish the expected SQLite projection'
    }
    Save-JournalScreenshot 'data-rebuild-test.png'
    Assert-Daily $dailyBody
    Send-JournalKey 0x1B
    Send-JournalText '恢复后继续写暂存的收藏'
    Send-JournalKey 0x80 # Ctrl+S in the original blank independent row.
    $staged = @(Get-IndependentEntries $fixture.Day | Where-Object { $_.Name -cne $copy.Name })
    if ($staged.Count -ne 1 -or (Read-Journal $staged[0].FullName).Body -cne '恢复后继续写暂存的收藏' -or
        (Read-Journal $staged[0].FullName).FrontMatter -cnotmatch 'favorite: true' -or
        (Get-FileHash -LiteralPath $copy.FullName).Hash -cne $copyHash) {
        throw 'A same-day trash restore lost the staged selection or its classification'
    }
}
if (@(Get-RecoveryFiles).Count) { throw 'Recovered checkpoint returned after closing the app' }
Assert-Daily $dailyBody
Write-Output "PASS: $folder (crash recovery, backup verification and isolated restore, Markdown and HTML, reversible trash, staged classification, SQLite rebuild)"
