# Run against an isolated copy. Never send keystrokes to the foreground app.
param(
    [switch] $Screenshot,
    [string] $Executable = (Join-Path $PSScriptRoot '../target/debug/ChronoFolio.exe')
)

$ErrorActionPreference = 'Stop'
$target = Join-Path $PSScriptRoot '../target'
$folder = Join-Path $target ("smoke-" + [guid]::NewGuid().ToString("N"))
$null = New-Item -ItemType Directory -Path $folder
$exe = Join-Path $folder 'ChronoFolio.exe'
Copy-Item -LiteralPath $Executable -Destination $exe
$data = New-Item -ItemType Directory -Path (Join-Path $folder 'data')
$legacyDraft = Join-Path $data.FullName 'draft.md'
[IO.File]::WriteAllText($legacyDraft, 'P0 draft · 保留 🍃')
$legacyHash = (Get-FileHash -LiteralPath $legacyDraft).Hash
$culture = [Globalization.CultureInfo]::InvariantCulture
$localDate = [DateTime]::Today
$today = $localDate.ToString('yyyy/MM/dd', $culture)
$dayFolder = Join-Path $data.FullName "entries/$today"
$daily = Join-Path $dayFolder 'daily.md'

. (Join-Path $PSScriptRoot 'window-tools.ps1')

$quickEntry = '独立记录'
foreach ($sample in @('日有页', '好', '长', $quickEntry)) {
    if ($sample -ceq '长') {
        $journal = Read-Journal $daily
        if ($journal.Body -cnotin @('日有页好', '好日有页')) { throw "Reopen/flush mismatch: $($journal.Body)" }
        $long = "测试段落 · Markdown 🍃 0123456789`n" * 1500
        [IO.File]::WriteAllText($daily, $journal.FrontMatter + $long)
    }
    Invoke-JournalWindow {
        if ($sample -ceq '长') {
            # Page down in the focused editor before inserting into the long body.
            $null = [Smoke.FolioWindow]::PostMessage($hwnd, 0x100, 0x22, 1)
            $null = [Smoke.FolioWindow]::PostMessage($hwnd, 0x101, 0x22, 1)
            Start-Sleep -Milliseconds 300
        }
        if ($sample -ceq $quickEntry) {
            # In read mode and focused read mode, typing must not mutate the daily journal.
            foreach ($key in @(0x73,0x75,0x75,0x72)) {
                $null = [Smoke.FolioWindow]::PostMessage($hwnd, 0x100, [uint32]$key, 1)
                $null = [Smoke.FolioWindow]::PostMessage($hwnd, 0x101, [uint32]$key, 1)
                Start-Sleep -Milliseconds 250
                $null = [Smoke.FolioWindow]::PostMessage($hwnd, 0x102, [uint32][char]'查', 1)
            }
            # F2 invokes the same command as Ctrl+N without modifying keyboard state.
            if (![Smoke.FolioWindow]::PostMessage($hwnd, 0x100, 0x71, 1) -or
                ![Smoke.FolioWindow]::PostMessage($hwnd, 0x101, 0x71, 1)) { throw 'F2 post failed' }
            Start-Sleep -Milliseconds 300
        }
        foreach ($letter in $sample.ToCharArray()) {
            if (![Smoke.FolioWindow]::PostMessage($hwnd, 0x102, [uint32]$letter, 1)) {throw "WM_CHAR failed"}
        }
        if ($sample -ceq '日有页') {
            Start-Sleep -Milliseconds 1400
            if (!(Test-Path -LiteralPath $daily -PathType Leaf) -or (Read-Journal $daily).Body -cne $sample) {
                throw "Autosave mismatch: $daily"
            }
        }
        if ($sample -ceq $quickEntry) {
            Send-JournalKey 0x74
            Send-JournalText '研发手记'
            Send-JournalKey 0x0D
            Send-JournalKey 0x76
            Send-JournalKey 0x77
            Send-JournalText '读书，Rust'
            Send-JournalKey 0x0D
        }
    }
    if ($sample -ceq '长') {
        $dailyBody = (Read-Journal $daily).Body
        if ($dailyBody.Length -ne ($long.Length + 1) -or $dailyBody.Replace('长', '') -cne $long) {
            throw "Long daily journal mismatch: $daily"
        }
        $dailyHash = (Get-FileHash -LiteralPath $daily).Hash
    }
}
$entries = @(Get-ChildItem -LiteralPath $dayFolder -Filter '*.md' -File | Where-Object { $_.Name -ne 'daily.md' })
if ($entries.Count -ne 1 -or (Read-Journal $entries[0].FullName).Body -cne $quickEntry) {
    throw "Independent entry mismatch: $dayFolder"
}
if ((Get-FileHash -LiteralPath $daily).Hash -ne $dailyHash) { throw "Independent entry modified the daily journal: $daily" }
if ((Get-FileHash -LiteralPath $legacyDraft).Hash -ne $legacyHash) { throw "Legacy draft changed: $legacyDraft" }
$header = (Read-Journal $entries[0].FullName).FrontMatter
if ($header -notmatch 'favorite: true' -or $header -notmatch '读书' -or $header -notmatch 'Rust') {throw "Classification not saved: $header"}
if ([IO.File]::ReadAllText((Join-Path $data.FullName '.chronofolio/notebooks.toml')) -notmatch '研发手记') {throw "Notebook missing"}
Write-Output "PASS: $dayFolder (daily autosave, close, reopen, long text, independent entry, legacy draft preserved, notebook, tags and favorite)"

& {
    $folder = Join-Path $target ('smoke-quick-' + [guid]::NewGuid().ToString('N'))
    $null = New-Item -ItemType Directory -Path $folder
    $exe = Join-Path $folder 'ChronoFolio.exe'
    Copy-Item -LiteralPath $Executable -Destination $exe
    $data = New-Item -ItemType Directory -Path (Join-Path $folder 'data')
    $quickTitle = '快速记录 · ChronoFolio'
    $quickDay = Join-Path $data.FullName "entries/$today"
    $quickDate = $localDate.ToString('yyyy-MM-dd', $culture)
    $mainDate = $localDate
    if ($Screenshot) { $mainDate = $localDate.AddDays(-1) }
    $mainDay = Join-Path $data.FullName ('entries/' + $mainDate.ToString('yyyy/MM/dd', $culture))
    $mainDraft = Join-Path $mainDay 'daily.md'

    Invoke-JournalWindow {
        try {
            $quickHwnd = Open-QuickWindow
            if ((Open-QuickWindow) -ne $quickHwnd) { throw 'Repeat F12 replaced the quick window' }
            Send-JournalText '待放弃的内容' $quickHwnd
            Start-Sleep -Milliseconds 1100
            if (Test-Path -LiteralPath $quickDay) { throw 'Quick draft autosaved before submission' }
            if (@(Get-ChildItem -LiteralPath (Join-Path $data.FullName '.chronofolio/recovery') -File -Filter '*.json' -ErrorAction SilentlyContinue).Count) {
                throw 'Quick draft retention must be opt-in'
            }
            Send-JournalKey 0x1B $quickHwnd
            if ($quickHwnd -notin @(Get-JournalWindows $p $quickTitle)) {
                throw 'First Escape discarded a dirty quick draft without confirmation'
            }
            Send-JournalKey 0x1B $quickHwnd
            if (@(Get-JournalWindows $p $quickTitle).Count -ne 0 -or (Test-Path -LiteralPath $quickDay)) {
                throw 'Confirming discard left a quick window or journal file'
            }

            $quickHwnd = Open-QuickWindow
            $retryText = '保存失败后重试'
            Send-JournalText $retryText $quickHwnd
            # A file where the day directory should be forces the first submit to fail.
            $null = [IO.Directory]::CreateDirectory((Split-Path -Parent $quickDay))
            $null = New-Item -ItemType File -Path $quickDay
            $blockerHash = (Get-FileHash -LiteralPath $quickDay).Hash
            try {
                Send-JournalKey 0x74 $quickHwnd
                if ($quickHwnd -notin @(Get-JournalWindows $p $quickTitle) -or
                    (Get-FileHash -LiteralPath $quickDay).Hash -ne $blockerHash) {
                    throw 'Failed submit closed the quick window or changed the blocking file'
                }
            } finally {
                Remove-Item -LiteralPath $quickDay
            }
            Send-JournalKey 0x74 $quickHwnd
            $retried = @(Get-IndependentEntries $quickDay)
            if (@(Get-JournalWindows $p $quickTitle).Count -ne 0 -or
                $retried.Count -ne 1 -or (Read-Journal $retried[0].FullName).Body -cne $retryText) {
                throw 'Retry did not preserve and save the quick draft exactly once'
            }

            if ($Screenshot) {
                # Select the new card without reloading the current day and edit its existing file.
                Send-JournalKey 0x7C # F13 selects slot one.
                Send-JournalText ' · 已刷新'
                Start-Sleep -Milliseconds 1100
                if ((Read-Journal $retried[0].FullName).Body -cne ($retryText + ' · 已刷新') -or
                    (Test-Path -LiteralPath (Join-Path $quickDay 'daily.md'))) {
                    throw 'The main window did not refresh the current day after a quick save'
                }
                Send-JournalKey 0x7A # F11 switches the main window to yesterday.
            }

            $mainText = '主窗口草稿'
            Send-JournalText $mainText
            $quickHwnd = Open-QuickWindow
            Send-JournalText '今天的散步' $quickHwnd
            Send-JournalKey 0x0D $quickHwnd
            Send-JournalText '沿湖走了一圈，风里有桂花香。🍃' $quickHwnd
            Start-Sleep -Milliseconds 1100
            if (@(Get-IndependentEntries $quickDay).Count -ne 1) {
                throw 'Typing the multiline quick draft created an entry before submission'
            }
            if ($Screenshot) { Save-JournalScreenshot 'quick-test.png' $quickHwnd 'quick-test.png' }
            if ($Screenshot) {
                Send-JournalKey 0x7D $quickHwnd # F14 dispatches Ctrl+Enter inside the quick window.
            } else {
                Send-JournalKey 0x74 $quickHwnd
            }
            $saved = @(Get-IndependentEntries $quickDay | Where-Object Name -NE $retried[0].Name)
            if (@(Get-JournalWindows $p $quickTitle).Count -ne 0 -or $saved.Count -ne 1) {
                throw 'Multiline quick submit did not close after saving one entry'
            }
            $quickJournal = Read-Journal $saved[0].FullName
            if ($quickJournal.Body -cne "今天的散步`n沿湖走了一圈，风里有桂花香。🍃" -or
                $quickJournal.FrontMatter -cnotmatch ('(?m)^date: "' + $quickDate + '"\r?$')) {
                throw "Multiline quick entry body or captured date mismatch: $($saved[0].FullName)"
            }
            Send-JournalText ' · 继续'
            Start-Sleep -Milliseconds 1100
            if ((Read-Journal $mainDraft).Body -cne ($mainText + ' · 继续')) {
                throw "Quick capture changed the main draft or its selected date: $mainDraft"
            }
            if ($Screenshot -and @(Get-IndependentEntries $mainDay).Count -ne 0) {
                throw "Quick capture created an entry on the main window's date: $mainDay"
            }

            $quickHwnd = Open-QuickWindow
            Send-JournalText '关闭前保留' $quickHwnd
            foreach ($handle in @($quickHwnd, $hwnd)) {
                if (![Smoke.FolioWindow]::PostMessage($handle, 0x10, 0, 0) -or $p.WaitForExit(500) -or
                    $quickHwnd -notin @(Get-JournalWindows $p $quickTitle) -or
                    $hwnd -notin @(Get-JournalWindows $p 'ChronoFolio · 日有页')) {
                    throw 'WM_CLOSE closed a window while the quick draft was dirty'
                }
            }
            Send-JournalKey 0x1B $quickHwnd
            if (@(Get-JournalWindows $p $quickTitle).Count -ne 0 -or
                @(Get-IndependentEntries $quickDay).Count -ne 2) {
                throw 'Discard after a close request left a quick window or saved its draft'
            }

            $null = Open-QuickWindow
            if (![Smoke.FolioWindow]::PostMessage($hwnd, 0x10, 0, 0) -or !$p.WaitForExit(5000)) {
                throw 'Closing the main window left an empty quick window running'
            }
            if (@(Get-IndependentEntries $quickDay).Count -ne 2) {
                throw 'Closing an empty quick window created a journal'
            }
        } finally {
            # Leave the process close guard clear if an assertion fails with a dirty draft.
            foreach ($handle in @(Get-JournalWindows $p $quickTitle)) {
                $null = [Smoke.FolioWindow]::PostMessage($handle, 0x100, 0x1B, 1)
                $null = [Smoke.FolioWindow]::PostMessage($handle, 0x101, 0x1B, 1)
                $null = [Smoke.FolioWindow]::PostMessage($handle, 0x100, 0x1B, 1)
                $null = [Smoke.FolioWindow]::PostMessage($handle, 0x101, 0x1B, 1)
            }
        }
    }
    Write-Output "PASS: $quickDay (single quick window, explicit submit, discard, retry, main draft preserved, protected close)"
}

$originalEntry = $entries[0].FullName
$originalHash = (Get-FileHash -LiteralPath $originalEntry).Hash
$entryDate = $localDate
if ($Screenshot) {
    # The visual-test build can select yesterday with F11 and the first card with F13.
    $entryDate = $localDate.AddDays(-1)
}
$templateDay = Join-Path $data.FullName ('entries/' + $entryDate.ToString('yyyy/MM/dd', $culture))
$isoDate = $entryDate.ToString('yyyy-MM-dd', $culture)
$initialNames = @(Get-IndependentEntries $templateDay | ForEach-Object Name)
$templates = New-Item -ItemType Directory -Path (Join-Path $data.FullName 'templates')
$templateFile = Join-Path $templates.FullName '复盘.md'
[IO.File]::WriteAllText($templateFile, "# {{date}} 复盘`n日志本：{{notebook}}")
$expected = "# $isoDate 复盘`n日志本：默认日志本"

Invoke-JournalWindow {
    # F10 on the populated daily entry must leave Enter with the editor.
    Send-JournalKey 0x79
    Send-JournalKey 0x0D
    Start-Sleep -Milliseconds 1100
    if ((Read-Journal $daily).Body -cne ($dailyBody + "`n")) {
        throw "F10 on a populated daily entry intercepted Enter: $daily"
    }
    Send-JournalKey 0x08
    Start-Sleep -Milliseconds 1100
    if ((Get-FileHash -LiteralPath $daily).Hash -ne $dailyHash) {
        throw "Daily journal changed after undoing the test keystroke: $daily"
    }

    if ($Screenshot) { Send-JournalKey 0x7A }
    Send-JournalKey 0x71 # F2 opens a blank independent draft.
    Send-JournalKey 0x79 # F10 opens the template chooser.
    Send-JournalKey 0x1B # Escape cancels the chooser.
    Start-Sleep -Milliseconds 1100
    if (@(Get-IndependentEntries $templateDay).Count -ne $initialNames.Count) {
        throw "Cancelling the template chooser created a file: $templateDay"
    }

    Send-JournalKey 0x79
    Send-JournalKey 0x0D
    Start-Sleep -Milliseconds 1400
    $added = @(Get-IndependentEntries $templateDay | Where-Object Name -NotIn $initialNames)
    if ($added.Count -ne 1) { throw "Template did not autosave before typing or closing: $templateDay" }
    $journal = Read-Journal $added[0].FullName
    if ($journal.Body -cne $expected -or $journal.FrontMatter -cnotmatch ('(?m)^date: "' + $isoDate + '"\r?$')) {
        throw "Applied template body or date mismatch: $($added[0].FullName)"
    }
    if ($Screenshot) {
        Save-JournalScreenshot 'manual-template.png'
    }
}

$first = @(Get-IndependentEntries $templateDay | Where-Object Name -NotIn $initialNames)[0]
$firstHash = (Get-FileHash -LiteralPath $first.FullName).Hash
$firstHeader = (Read-Journal $first.FullName).FrontMatter
$restartEdit = '重启后补记'
[IO.File]::WriteAllText($templateFile, '# {{date}} 更新版')

Invoke-JournalWindow {
    if ((Get-FileHash -LiteralPath $first.FullName).Hash -ne $firstHash) {
        throw "Reopening after a template edit changed an existing file: $($first.FullName)"
    }
    if ($Screenshot) {
        Send-JournalKey 0x7A
        Send-JournalKey 0x7C
        Send-JournalText $restartEdit
        Start-Sleep -Milliseconds 1100
        if ((Read-Journal $first.FullName).Body -cne ($expected + $restartEdit)) {
            throw "Reopened template entry lost its original text or did not save the edit: $($first.FullName)"
        }
    }
    Send-JournalKey 0x71
    Send-JournalKey 0x79
    Send-JournalKey 0x0D
    Start-Sleep -Milliseconds 1400
    $new = @(Get-IndependentEntries $templateDay | Where-Object Name -NotIn ($initialNames + $first.Name))
    if ($new.Count -ne 1 -or (Read-Journal $new[0].FullName).Body -cne "# $isoDate 更新版") {
        throw "Changed template body mismatch: $templateDay"
    }
}
if ($Screenshot) {
    $firstJournal = Read-Journal $first.FullName
    if ($firstJournal.Body -cne ($expected + $restartEdit) -or $firstJournal.FrontMatter -cne $firstHeader) {
        throw "Applying an edited template changed the reopened entry: $($first.FullName)"
    }
    if (Test-Path -LiteralPath (Join-Path $templateDay 'daily.md')) {
        throw "Applying a template to an independent entry created a daily journal: $templateDay"
    }
} elseif ((Get-FileHash -LiteralPath $first.FullName).Hash -ne $firstHash) {
    throw "Applying an edited template changed the previous entry: $($first.FullName)"
}
if ((Get-FileHash -LiteralPath $originalEntry).Hash -ne $originalHash -or
    (Get-FileHash -LiteralPath $daily).Hash -ne $dailyHash -or
    (Get-FileHash -LiteralPath $legacyDraft).Hash -ne $legacyHash) {
    throw "Template workflow changed a pre-existing journal: $dayFolder"
}
Write-Output "PASS: $templateDay (template cancel, nonempty editor, autosave without typing, restart, updated template and existing journals)"

$managedName = '01周记'
$managedFile = Join-Path $templates.FullName "$managedName.md"
$managedBody = '# {{date}} · {{notebook}}'
$managedExpected = "# $isoDate · 默认日志本"
$editSuffix = ' · 修订'
$bookConfig = Join-Path $data.FullName '.chronofolio/notebooks.toml'
$beforeDefault = @(Get-IndependentEntries $templateDay | ForEach-Object Name)
$journalHashes = @{}
foreach ($path in (@($daily, $legacyDraft, $originalEntry) + @(Get-IndependentEntries $templateDay | ForEach-Object FullName))) {
    $journalHashes[$path] = (Get-FileHash -LiteralPath $path).Hash
}
$manualTemplateHash = (Get-FileHash -LiteralPath $templateFile).Hash

Invoke-JournalWindow {
    if ($Screenshot) { Send-JournalKey 0x7A }
    Send-JournalKey 0x70 # F1 opens template management.
    Send-JournalKey 0x71 # F2 starts a new template and focuses its name.
    Send-JournalText $managedName
    Send-JournalKey 0x0D # Enter moves from the name to the template body.
    Send-JournalText $managedBody
    Send-JournalKey 0x73 # F4 previews the template with expanded variables.
    if (Test-Path -LiteralPath $managedFile) { throw "Preview saved a template: $managedFile" }
    Send-JournalKey 0x73
    Send-JournalKey 0x1B # Dirty templates must stay open on Esc and WM_CLOSE.
    if (![Smoke.FolioWindow]::PostMessage($hwnd, 0x10, 0, 0) -or $p.WaitForExit(500)) {
        throw 'Window closed with an unsaved template'
    }
    Send-JournalKey 0x74 # F5 saves and stays in the manager.
    if (!(Test-Path -LiteralPath $managedFile -PathType Leaf) -or
        [IO.File]::ReadAllText($managedFile) -cne $managedBody) {
        throw "Managed template was not saved with its original variables: $managedFile"
    }
    Send-JournalKey 0x76 # F7 sets this saved template as the default for the selected notebook.
    if ([IO.File]::ReadAllText($bookConfig) -cnotmatch '(?m)^default_template = "01周记"\r?$') {
        throw "Notebook default template was not saved: $bookConfig"
    }
    if ($Screenshot) {
        Send-JournalKey 0x73
        Save-JournalScreenshot 'native-test.png'
        Send-JournalKey 0x73
    }
    Send-JournalKey 0x1B
    if (@(Get-IndependentEntries $templateDay).Count -ne $beforeDefault.Count) {
        throw "Managing templates created a journal entry: $templateDay"
    }
}

Invoke-JournalWindow {
    if ($Screenshot) { Send-JournalKey 0x7A }
    Send-JournalKey 0x71 # A normal new entry automatically applies the persisted default.
    Start-Sleep -Milliseconds 1400
    $added = @(Get-IndependentEntries $templateDay | Where-Object Name -NotIn $beforeDefault)
    if ($added.Count -ne 1 -or (Read-Journal $added[0].FullName).Body -cne $managedExpected) {
        throw "Persisted default template did not autosave the expanded entry: $templateDay"
    }
    $journalHashes[$added[0].FullName] = (Get-FileHash -LiteralPath $added[0].FullName).Hash

    Send-JournalKey 0x70 # The manager opens the first template, 01周记, at the end of its body.
    Send-JournalText $editSuffix
    # Restore the isolated fixture baseline after a conflict and retry without retyping.
    [IO.File]::WriteAllText($managedFile, '外部修改')
    Send-JournalKey 0x74
    if ([IO.File]::ReadAllText($managedFile) -cne '外部修改') {
        throw 'Stale template overwrote an external edit'
    }
    [IO.File]::WriteAllText($managedFile, $managedBody)
    Send-JournalKey 0x74
    Send-JournalKey 0x1B
    if ([IO.File]::ReadAllText($managedFile) -cne ($managedBody + $editSuffix)) {
        throw "Editing the managed template did not update its file: $managedFile"
    }

    Send-JournalKey 0x71
    Start-Sleep -Milliseconds 1400
    $reapplied = @(Get-IndependentEntries $templateDay | Where-Object Name -NotIn ($beforeDefault + $added[0].Name))
    if ($reapplied.Count -ne 1 -or (Read-Journal $reapplied[0].FullName).Body -cne ($managedExpected + $editSuffix)) {
        throw "New entry did not pick up the edited default template: $templateDay"
    }
    $journalHashes[$reapplied[0].FullName] = (Get-FileHash -LiteralPath $reapplied[0].FullName).Hash

    # The detached window always expands today's default, even while backdating.
    $beforeQuick = @(Get-IndependentEntries $dayFolder | ForEach-Object Name)
    $quickTitle = '快速记录 · ChronoFolio'
    $quickHwnd = Open-QuickWindow
    Start-Sleep -Milliseconds 1100
    Send-JournalKey 0x1B $quickHwnd
    if (@(Get-JournalWindows $p $quickTitle).Count -or
        @(Get-IndependentEntries $dayFolder).Count -ne $beforeQuick.Count) {
        throw 'An untouched template was saved or blocked cancellation'
    }
    $quickHwnd = Open-QuickWindow
    Send-JournalText ' · 独立窗口' $quickHwnd
    Send-JournalKey 0x74 $quickHwnd
    $fromQuick = @(Get-IndependentEntries $dayFolder | Where-Object Name -NotIn $beforeQuick)
    $expanded = "# $($localDate.ToString('yyyy-MM-dd', $culture)) · 默认日志本$editSuffix · 独立窗口"
    if ($fromQuick.Count -ne 1 -or (Read-Journal $fromQuick[0].FullName).Body -cne $expanded) {
        throw 'Quick window did not use the default template and opening date'
    }
    Send-JournalText ' · 继续写'
    Start-Sleep -Milliseconds 1100
    if ((Read-Journal $reapplied[0].FullName).Body -cne ($managedExpected + $editSuffix + ' · 继续写') -or
        (Read-Journal $fromQuick[0].FullName).Body -cne $expanded) {
        throw 'Quick save unexpectedly switched the active independent entry'
    }
    $journalHashes[$reapplied[0].FullName] = (Get-FileHash -LiteralPath $reapplied[0].FullName).Hash
    $journalHashes[$fromQuick[0].FullName] = (Get-FileHash -LiteralPath $fromQuick[0].FullName).Hash
}

$beforeMissing = @(Get-IndependentEntries $templateDay | ForEach-Object Name)
$bookConfigHash = (Get-FileHash -LiteralPath $bookConfig).Hash
$fallback = '缺少模板时仍可记录'
Move-Item -LiteralPath $managedFile -Destination (Join-Path $data.FullName "$managedName.md.disabled")
Invoke-JournalWindow {
    if ($Screenshot) { Send-JournalKey 0x7A }
    Send-JournalKey 0x71
    Start-Sleep -Milliseconds 1100
    if (@(Get-IndependentEntries $templateDay).Count -ne $beforeMissing.Count) {
        throw "Missing default template created a file before typing: $templateDay"
    }
    Send-JournalText $fallback
    Start-Sleep -Milliseconds 1400
    $added = @(Get-IndependentEntries $templateDay | Where-Object Name -NotIn $beforeMissing)
    if ($added.Count -ne 1 -or (Read-Journal $added[0].FullName).Body -cne $fallback) {
        throw "Missing default template did not fall back to an editable blank entry: $templateDay"
    }
}
if ((Get-FileHash -LiteralPath $bookConfig).Hash -ne $bookConfigHash) {
    throw "Missing template changed the notebook configuration: $bookConfig"
}
if ((Get-FileHash -LiteralPath $templateFile).Hash -ne $manualTemplateHash) {
    throw "Managing another template modified the original template: $templateFile"
}
foreach ($path in $journalHashes.Keys) {
    if ((Get-FileHash -LiteralPath $path).Hash -ne $journalHashes[$path]) {
        throw "Managing templates changed an existing journal: $path"
    }
}
Write-Output "PASS: $templateDay (template management, default assignment, restart, default edits, missing template fallback, existing journals preserved)"
