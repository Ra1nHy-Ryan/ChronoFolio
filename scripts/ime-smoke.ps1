#Requires -Version 7.2
# Inspect the Windows IME positions set for this test window. No keyboard layout is changed.
[CmdletBinding()]
param(
    [string] $Executable = (Join-Path $PSScriptRoot '../target/debug/ChronoFolio.exe'),
    [switch] $Screenshot
)
$ErrorActionPreference = 'Stop'
$target = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../target'))
$folder = Join-Path $target ('smoke-ime-' + [guid]::NewGuid().ToString('N'))
$null = New-Item -Path $folder -ItemType Directory
$exe = Join-Path $folder 'ChronoFolio.exe'
Copy-Item -LiteralPath $Executable -Destination $exe
$data = New-Item -Path (Join-Path $folder 'data') -ItemType Directory
. (Join-Path $PSScriptRoot 'window-tools.ps1')
. (Join-Path $PSScriptRoot 'desktop-tools.ps1')

function Get-EditorMetrics([string] $Name, [IntPtr] $Handle = $hwnd) {
    $results = Join-Path $folder 'position.txt'
    # Painting associates an input context, then GPUI positions the IME for this window.
    foreach ($frame in 1..2) {
        if (-not [Smoke.FolioWindow]::PostMessage($Handle, 0x000F, 0, 0)) { throw 'WM_PAINT failed' }
        Start-Sleep -Milliseconds 120
    }
    if (-not [Smoke.FolioWindow]::PostMessage($Handle, 0x010D, 0, 0)) { throw 'WM_IME_STARTCOMPOSITION failed' }
    try {
        Send-JournalKey 0x86 $Handle # F23 reads client and IME coordinates on the UI thread.
        if (-not (Test-Path -LiteralPath $results -PathType Leaf)) {throw 'Missing IME probe. Use the visual-test build.'}
        $point = Get-Content -Raw -LiteralPath $results | ConvertFrom-StringData
        Move-Item -LiteralPath $results -Destination (Join-Path $folder "$Name.txt")
        Write-Output "$Name client $($point.width)x$($point.height), caret ($($point.x),$($point.y)), candidate $($point.candidate) ($($point.cx),$($point.cy)), composition $($point.composition) ($($point.ax),$($point.ay))"
        if ($point.visible -ne 'true' -or [int]$point.x -lt 0 -or [int]$point.x -ge [int]$point.width -or
            [int]$point.y -lt 0 -or [int]$point.y -ge [int]$point.height) {
            throw "Caret is outside the focused editor: $Name in $folder"
        }
        if ($point.candidate -ne 'true' -or $point.composition -ne 'true' -or
            $point.cx -ne $point.x -or $point.cy -ne $point.y -or $point.ax -ne $point.x -or $point.ay -ne $point.y) {
            throw "The Windows input-method coordinates differ from the caret: $Name in $folder"
        }
    } finally {
        $null = [Smoke.FolioWindow]::PostMessage($Handle, 0x010E, 0, 0)
    }
}

function Test-ScaleChanges([string] $Start, [IntPtr] $Handle = $hwnd) {
    $original = Get-Content -Raw -LiteralPath (Join-Path $folder "$Start.txt") | ConvertFrom-StringData
    $seen = @()
    foreach ($number in 1..3) {
        Send-JournalKey 0x7C $Handle # F13 sends a simulated WM_DPICHANGED to the isolated window.
        $name = "$Start-scale-$number"
        Get-EditorMetrics $name $Handle
        $point = Get-Content -Raw -LiteralPath (Join-Path $folder "$name.txt") | ConvertFrom-StringData
        $dpi = [int]$point.dpi
        if ($dpi -notin @(96,144,192) -or $dpi -in $seen -or $point.offset -ne $original.offset) {
            throw "Scale change or caret preservation failed in $name, DPI $dpi"
        }
        $seen += $dpi
        foreach ($axis in @('width','height')) {
            $expected = [int]$original[$axis] * $dpi / [int]$original.dpi
            if ([Math]::Abs([int]$point[$axis] - $expected) -gt 3) {
                throw "Unexpected $axis at simulated DPI $dpi in $name"
            }
        }
    }
    Write-Output "PASS: simulated Windows DPI sequence $($seen -join ', ') for $Start with unchanged caret offset and exact IME positions"
}

$day = [DateTime]::Today.ToString('yyyy/MM/dd', [Globalization.CultureInfo]::InvariantCulture)
$directory = [IO.Directory]::CreateDirectory((Join-Path $data.FullName "entries/$day"))
$path = Join-Path $directory.FullName 'daily.md'
$displays = [Smoke.DesktopProbe]::Displays()
$quickTitle = '快速记录 · ChronoFolio'
$header = "---`r`ntime: '08:00'`r`n---`r`n"
foreach ($length in @(1,120)) {
    $lines = foreach ($i in 1..$length) { "山边步道第 $i 行，晨雾都散了。" }
    $text = $header + ($lines -join "`r`n")
    [IO.File]::WriteAllText($path, $text)
    Invoke-JournalWindow {
        Send-JournalText '星空'
        Get-EditorMetrics "ime-lines-$length"
        if ($Screenshot) { Save-JournalScreenshot "ime-lines-$length.png" }
        if ($length -gt 1) {
            Send-JournalKey 0x21 # Page Up
            Get-EditorMetrics 'page-up'
            $end = Get-Content -Raw -LiteralPath (Join-Path $folder "ime-lines-$length.txt") | ConvertFrom-StringData
            $prior = Get-Content -Raw -LiteralPath (Join-Path $folder 'page-up.txt') | ConvertFrom-StringData
            if ([int]$prior.offset -ge [int]$end.offset) { throw 'Page Up did not navigate into earlier text' }
            Send-JournalKey 0x22 # Page Down
            Get-EditorMetrics 'page-down'
            $next = Get-Content -Raw -LiteralPath (Join-Path $folder 'page-down.txt') | ConvertFrom-StringData
            if ([int]$next.offset -le [int]$prior.offset) { throw 'Page Down did not navigate into later text' }
            for ($i=0; $i -lt $displays.Count; $i++) {
                [Smoke.DesktopProbe]::Resize($hwnd,860,520,$displays[$i])
                Start-Sleep -Milliseconds 400
                Get-EditorMetrics "compact-$i"
                if ($Screenshot) { Save-JournalScreenshot "ime-compact-$i.png" }
                Send-JournalKey 0x75 # F6 switches to unadorned editing.
                Get-EditorMetrics "focused-$i"
                Send-JournalKey 0x75
            }
        }
    }
    if ([IO.File]::ReadAllText($path) -cne ($text+'星空')) {throw 'Unexpected edit while checking IME placement'}
}
$templates = [IO.Directory]::CreateDirectory((Join-Path $data.FullName 'templates'))
$config = [IO.Directory]::CreateDirectory((Join-Path $data.FullName '.chronofolio'))
[IO.File]::WriteAllText((Join-Path $config.FullName 'notebooks.toml'), @'
[[notebooks]]
id = "default"
name = "默认日志本"
archived = false
default_template = "长模板"
'@)
[IO.File]::WriteAllText((Join-Path $templates.FullName '长模板.md'), ($lines -join "`r`n"))
Invoke-JournalWindow {
    Send-JournalKey 0x70 # F1 opens the registered long template.
    Get-EditorMetrics 'template'
    if ($Screenshot) { Save-JournalScreenshot 'ime-template.png' }
    Send-JournalKey 0x1B
    $quick = Open-QuickWindow
    try {
        Get-EditorMetrics 'quick' $quick
        if ($Screenshot) { Save-JournalScreenshot 'ime-quick.png' $quick 'quick-test.png' }
        [Smoke.DesktopProbe]::Resize($quick,400,290,$displays[0])
        Start-Sleep -Milliseconds 350
        Get-EditorMetrics 'quick-compact' $quick
        Test-ScaleChanges 'quick-compact' $quick
    } finally {
        Send-JournalKey 0x1B $quick
    }
}
$longLines = foreach ($i in 1..1499) { "山边步道第 $i 行，晨雾都散了。" }
$mixedPrefix = $header + ($longLines -join "`r`n") + "`r`n前景🌄，"
$original = $mixedPrefix + '选择🐼。'
$replaced = $mixedPrefix + '替换🌙。'
$pasted = $mixedPrefix + '替换🌙粘贴📝。'
[IO.File]::WriteAllText($path, $original)
Invoke-JournalWindow {
    Send-JournalKey 0x81 # F18 opens split mode.
    Get-EditorMetrics 'split-1500'
    foreach ($step in @(
        @{ Key = 0x82; Expected = $replaced; Name = 'replace the mixed selection' }
        @{ Key = 0x83; Expected = $pasted;   Name = 'paste Chinese and emoji' }
        @{ Key = 0x85; Expected = $replaced; Name = 'undo paste' }
        @{ Key = 0x85; Expected = $original; Name = 'undo replacement' }
        @{ Key = 0x87; Expected = $replaced; Name = 'redo replacement' }
        @{ Key = 0x87; Expected = $pasted;   Name = 'redo paste' }
    )) {
        Send-JournalKey $step.Key
        Send-JournalKey 0x80 # F17 dispatches Ctrl+S.
        if ([IO.File]::ReadAllText($path) -cne $step.Expected) {
            throw "Incorrect saved text after mixed input step '$($step.Name)' in $folder"
        }
    }
    Get-EditorMetrics 'split-after-redo'
    Test-ScaleChanges 'split-after-redo'
}
Write-Output "PASS: $folder (Windows IME coordinates, page navigation, short and long text, compact, focus, template and quick windows, mixed selection, paste and undo/redo in split mode)"
