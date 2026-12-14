# Run against staged copies. Every native event targets a window of the test process.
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
$quickTitle = '快速记录 · ChronoFolio'
$localFolder = [DateTime]::Today.ToString('yyyy/MM/dd', [Globalization.CultureInfo]::InvariantCulture)

. (Join-Path $PSScriptRoot 'window-tools.ps1')

function New-SettingsFixture([string] $Label) {
    $directory = Join-Path $target ("smoke-settings-$Label-" + [guid]::NewGuid().ToString('N'))
    $null = New-Item -ItemType Directory -Path $directory
    $binary = Join-Path $directory 'ChronoFolio.exe'
    Copy-Item -LiteralPath $sourceExecutable -Destination $binary
    $workspace = New-Item -ItemType Directory -Path (Join-Path $directory 'data')
    $configDir = New-Item -ItemType Directory -Path (Join-Path $workspace.FullName '.chronofolio')
    [pscustomobject]@{
        Folder = $directory
        Exe = $binary
        Data = $workspace
        Config = $configDir.FullName
        Day = (Join-Path $workspace.FullName "entries/$localFolder")
    }
}

function Assert-AppendedDaily([string] $Body) {
    if (!(Test-Path -LiteralPath $daily -PathType Leaf)) { throw "Daily journal missing: $daily" }
    $record = Read-Journal $daily
    if ($record.Body -cne $Body -or $record.FrontMatter -cne $seedHeader) {
        throw "Append changed the expected body or original front matter: $daily"
    }
    if (@(Get-IndependentEntries $dayFolder).Count) {
        throw 'Append strategy unexpectedly created an independent entry'
    }
}

function Submit-AppendedQuick([string] $Text, [string] $Before, [switch] $CheckReuse) {
    try {
        $quickHwnd = Open-QuickWindow
        if ($CheckReuse -and (Open-QuickWindow) -ne $quickHwnd) {
            throw 'Repeated F12 replaced the quick window'
        }
        Send-JournalText $Text $quickHwnd
        Start-Sleep -Milliseconds 1000
        Assert-AppendedDaily $Before
        Send-JournalKey 0x74 $quickHwnd # F5 uses the production submit binding.
        if (@(Get-JournalWindows $p $quickTitle).Count) {
            throw 'Successful append left the quick window open'
        }
    } finally {
        # On assertion failure, close only the quick window belonging to this process.
        for ($attempt = 0; $attempt -lt 2; $attempt++) {
            foreach ($handle in @(Get-JournalWindows $p $quickTitle)) {
                Send-JournalKey 0x1B $handle
            }
        }
    }
}

$production = New-SettingsFixture 'append'
$folder = $production.Folder
$exe = $production.Exe
$data = $production.Data
$dayFolder = $production.Day
$daily = Join-Path $dayFolder 'daily.md'
$settingsFile = Join-Path $production.Config 'settings.toml'
$settingsSource = @'
hotkey_enabled = false
hotkey = "Ctrl+Alt+J"
quick_target = "append_daily"
autosave_ms = 0
future = "preserved"
'@
[IO.File]::WriteAllText($settingsFile, $settingsSource)
$seedHeader = "---`ntime: '10:00'`nnotebook: 'default'`ntags: [旧标签]`nfavorite: true`n# 唯一的来源注释`n---`n"
$seedBody = "## 每日记录`r`n已有内容"
$dirtySuffix = ' · 主窗口缓冲'
$firstQuick = '快速写入一'
$secondQuick = '重启后追加'
$afterFirst = "$seedBody$dirtySuffix`r`n`r`n$firstQuick"
$afterSecond = "$afterFirst`r`n`r`n$secondQuick"
$null = [IO.Directory]::CreateDirectory($dayFolder)
[IO.File]::WriteAllText($daily, $seedHeader + $seedBody)

Invoke-JournalWindow {
    Send-JournalText $dirtySuffix
    Start-Sleep -Milliseconds 1100
    Assert-AppendedDaily $seedBody
    Submit-AppendedQuick $firstQuick $seedBody -CheckReuse
    Assert-AppendedDaily $afterFirst
}
Assert-AppendedDaily $afterFirst
Invoke-JournalWindow {
    Assert-AppendedDaily $afterFirst
    Submit-AppendedQuick $secondQuick $afterFirst
    Assert-AppendedDaily $afterSecond
}
Assert-AppendedDaily $afterSecond
if ([IO.File]::ReadAllText($settingsFile) -cne $settingsSource) {
    throw 'Using the saved settings unexpectedly rewrote their file'
}
Write-Output "PASS: $dayFolder (manual autosave, committed dirty main buffer, one quick window, exact append, preserved front matter, restart)"

if (!$Screenshot) { return }

$visual = New-SettingsFixture 'visual'
$folder = $visual.Folder
$exe = $visual.Exe
$data = $visual.Data
$dayFolder = $visual.Day
$daily = Join-Path $dayFolder 'daily.md'
$dayFile = Join-Path $dayFolder 'day.toml'
$settingsFile = Join-Path $visual.Config 'settings.toml'
$definitionFile = Join-Path $visual.Config 'properties.toml'
$dayField = 'adbc1e97-28ce-43d6-996a-cc7bec327b78'
$entryField = 'cded2f51-3643-4639-8a64-9b5fb6445686'
$newName = '写作地点'
$entryBody = "# 单篇属性示例`n正文保留 🍃"
[IO.File]::WriteAllText($settingsFile, "$settingsSource # keep")
[IO.File]::WriteAllText($definitionFile, @"
# Portable properties fixture
[[fields]]
id = "$dayField"
name = "记录计数"
scope = "day"
kind = "number"

[[fields]]
id = "$entryField"
name = "已完成"
scope = "entry"
kind = "bool"
"@)

Invoke-JournalWindow {
    $completed = $false
    try {
        Send-JournalKey 0x7E # F15 dispatches the real Ctrl+, shortcut.
        Send-JournalKey 0x7E # Stage the quick-target and autosave controls.
        Send-JournalKey 0x74 # F5 saves preferences.
        $savedSettings = [IO.File]::ReadAllText($settingsFile)
        if ($savedSettings -cnotmatch '(?m)^autosave_ms = 2000\r?$' -or
            $savedSettings -cnotmatch '(?m)^quick_target = "independent"\r?$' -or
            $savedSettings -cnotmatch '(?m)^future = "preserved" # keep\r?$') {
            throw "Settings controls did not save or overwrote unknown content: $settingsFile"
        }
        Save-JournalScreenshot 'settings-test.png'
        Send-JournalKey 0x1B

        Send-JournalKey 0x7F # F16 dispatches the real Ctrl+Shift+P shortcut.
        Send-JournalKey 0x7F # Open the day-number input and focus it.
        Send-JournalText '0'
        if (Test-Path -LiteralPath $dayFolder) { throw 'Unsaved property created a day' }
        if (![Smoke.FolioWindow]::PostMessage($hwnd, 0x10, 0, 0) -or $p.WaitForExit(400)) {
            throw 'Window closed with an unsaved property value'
        }
        Send-JournalKey 0x74
        $dayPattern = '(?m)^{0}[ \t]*=[ \t]*0\r?$' -f $dayField
        if (!(Test-Path -LiteralPath $dayFile -PathType Leaf) -or
            [IO.File]::ReadAllText($dayFile) -cnotmatch $dayPattern -or
            (Test-Path -LiteralPath $daily) -or @(Get-IndependentEntries $dayFolder).Count) {
            throw 'Saving a daily zero did not write day.toml alone'
        }

        Send-JournalKey 0x80 # F17 opens field definitions.
        Send-JournalKey 0x80 # Focus the new definition name input.
        Send-JournalText $newName
        Send-JournalKey 0x74
        $savedDefinitions = [IO.File]::ReadAllText($definitionFile)
        $createdDefinition = '(?m)^\[\[fields\]\]\r?\nid = "[a-f0-9-]{{36}}"\r?\nname = "{0}"\r?\nscope = "day"\r?\nkind = "text"\r?$' -f $newName
        if ($savedDefinitions -cnotmatch $createdDefinition -or
            !$savedDefinitions.StartsWith('# Portable properties fixture')) {
            throw "Field editor did not save the new definition and original metadata: $definitionFile"
        }
        Save-JournalScreenshot 'field-definitions-test.png'
        Send-JournalKey 0x1B

        Send-JournalKey 0x71 # F2 creates an independent draft.
        Send-JournalText '# 单篇属性示例'
        Send-JournalKey 0x0D
        Send-JournalText '正文保留 🍃'
        Send-JournalKey 0x80 # Dispatch Ctrl+S from the journal editor.
        $entries = @(Get-IndependentEntries $dayFolder)
        if ($entries.Count -ne 1 -or (Read-Journal $entries[0].FullName).Body -cne $entryBody) {
            throw 'The independent journal did not save through Ctrl+S'
        }
        Send-JournalKey 0x7F
        Send-JournalKey 0x7F # Select false from the entry Boolean control.
        Send-JournalKey 0x74
        $savedEntry = Read-Journal $entries[0].FullName
        $entryPattern = '(?m)^[ \t]+[''"]?{0}[''"]?:[ \t]+false\r?$' -f $entryField
        if ($savedEntry.FrontMatter -cnotmatch $entryPattern -or $savedEntry.Body -cne $entryBody -or
            [IO.File]::ReadAllText($dayFile) -cnotmatch $dayPattern -or (Test-Path -LiteralPath $daily)) {
            throw 'The saved false value, original entry body, or daily zero is missing'
        }
        Save-JournalScreenshot 'field-values-test.png'
        Send-JournalKey 0x1B
        $completed = $true
    } finally {
        if (!$completed -and !$p.HasExited) {
            Send-JournalKey 0x80 # Discard a dirty visual-test form so the shared close can proceed.
            Send-JournalKey 0x1B
        }
    }
}
Write-Output "PASS: $dayFolder (settings controls, property creation, daily zero, saved entry false, dirty-close protection)"
