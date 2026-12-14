#Requires -Version 7.2
# All posted messages and all resizing are scoped to the isolated application's own windows.
[CmdletBinding()]
param(
    [string] $Executable = (Join-Path $PSScriptRoot '../target/debug/ChronoFolio.exe'),
    [switch] $Screenshot
)
$ErrorActionPreference = 'Stop'
$target = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\target'))
$folder = Join-Path $target ('smoke-resilience-' + [guid]::NewGuid().ToString('N'))
$null = New-Item -Path $folder -ItemType Directory
$exe = Join-Path $folder 'ChronoFolio.exe'
Copy-Item -LiteralPath $Executable -Destination $exe
$data = New-Item -Path (Join-Path $folder 'data') -ItemType Directory
. (Join-Path $PSScriptRoot 'window-tools.ps1')
. (Join-Path $PSScriptRoot 'desktop-tools.ps1')
$quickTitle = '快速记录 · ChronoFolio'
$today = [DateTime]::Today.ToString('yyyy/MM/dd', [Globalization.CultureInfo]::InvariantCulture)
$dayFolder = Join-Path $data.FullName "entries/$today"
$null = [IO.Directory]::CreateDirectory($dayFolder)
$daily = Join-Path $dayFolder 'daily.md'
$configDir = [IO.Directory]::CreateDirectory((Join-Path $data.FullName '.chronofolio'))
$config = Join-Path $configDir.FullName 'settings.toml'
$initial = "---`r`ntime: `"09:30:00`"`r`nuser_key: 40`r`n---`r`n# 今日手记`r`n"
[IO.File]::WriteAllText($daily,$initial)
[IO.File]::WriteAllText($config, "autosave_ms = 800`nhotkey_enabled = true`nhotkey = 'Ctrl+Alt+Shift+9'`n")
if (-not [Smoke.DesktopProbe]::Available(8) -or -not [Smoke.DesktopProbe]::Available(9)) {
    throw 'The two proposed test shortcuts are already occupied. The test did not change their owners.'
}
if ($Screenshot) {
    if (-not [Smoke.DesktopProbe]::Reserve(9)) {throw 'Could not reserve collision fixture'}
    $script:held = $true
    try {
        Invoke-JournalWindow {
            Save-JournalScreenshot 'hotkey-busy.png'
            $quick = Open-QuickWindow
            Send-JournalKey 0x1b $quick
            [Smoke.DesktopProbe]::Release(9)
            $script:held = $false
            if (-not [Smoke.DesktopProbe]::Available(9)) {throw 'Unexpected retry without user action'}
            Send-JournalKey 0x7e # F15, actual Ctrl+, binding.
            Send-JournalKey 0x74 # F5, retry.
            if ([Smoke.DesktopProbe]::Available(9)) {throw 'Shortcut retry did not register'}
            Send-JournalKey 0x87 # F24 changes the settings field to Ctrl+Alt+Shift+8.
            Send-JournalKey 0x74
            if (-not [Smoke.DesktopProbe]::Available(9) -or [Smoke.DesktopProbe]::Available(8)) {
                throw 'Shortcut replacement did not release the previous registration'
            }
            Send-JournalKey 0x1b
            Send-JournalKey 0x87 # Queue WM_HOTKEY on our app's registration thread.
            Start-Sleep -Milliseconds 300
            $handles = @(Get-JournalWindows $p $quickTitle)
            if ($handles.Count -ne 1) {throw 'Shortcut listener failed to open Quick'}
            Send-JournalKey 0x87
            $again = @(Get-JournalWindows $p $quickTitle)
            if ($again.Count -ne 1 -or $again[0] -ne $handles[0]) {throw 'Shortcut failed to reuse Quick'}
            Send-JournalKey 0x1b $handles[0]
        }
    } finally {
        if ($script:held) { [Smoke.DesktopProbe]::Release(9) }
    }
    if (-not [Smoke.DesktopProbe]::Available(8)) {throw 'Registration leaked after exit'}
    if ([IO.File]::ReadAllText($config) -notmatch 'Ctrl\+Alt\+Shift\+8') {throw 'Hotkey choice missing on disk'}
    Write-Output 'PASS: occupied hotkey, app fallback, registration retry, switch, message forwarding and repeated activation'
} else {
    Invoke-JournalWindow {
        if ([Smoke.DesktopProbe]::Available(9)) {throw 'Opt-in production shortcut was not registered'}
        $quick = Open-QuickWindow
        Send-JournalKey 0x1b $quick
    }
}
if (-not [Smoke.DesktopProbe]::Available(9)) {throw 'Shortcut registration leaked after shutdown'}
[IO.File]::WriteAllText($config, "autosave_ms = 800`nhotkey_enabled = false`n")
$displays = [Smoke.DesktopProbe]::Displays()
Write-Output "Displays available for window checks: $($displays.Count)"
if ($Screenshot) {
    Invoke-JournalWindow {
        Send-JournalText '清晨'
        Send-JournalKey 0x87 # Start composing before the autosave timer expires.
        Start-Sleep -Milliseconds 1000
        if ([IO.File]::ReadAllText($daily) -cne $initial) { throw 'Autosaved during composition' }
        Send-JournalKey 0x86 # Cancel the marked text without a new committed edit.
        Start-Sleep -Milliseconds 850
        if ([IO.File]::ReadAllText($daily) -cne ($initial+'清晨')) { throw 'Cancelled composition stranded the pending autosave' }
    }
    [IO.File]::WriteAllText($daily,$initial)
    Write-Output 'PASS: cancelling an IME composition resumes the previous committed autosave'
}
Invoke-JournalWindow {
    if (-not [Smoke.DesktopProbe]::Available(9)) { throw 'Disabled shortcut still reserved' }
    if ($Screenshot) {
        Send-JournalKey 0x87 # Enter marked composition using Ely's UTF-16 API.
        Start-Sleep -Milliseconds 1000
        Send-JournalKey 0x80 # F17 requests Ctrl+S.
        Send-JournalKey 0x7a # F11 requests yesterday.
        if ([IO.File]::ReadAllText($daily) -cne $initial) { throw 'Uncommitted composition reached disk' }
        Send-JournalKey 0x87 # Commit 上海 plus one supplementary-plane character.
        Start-Sleep -Milliseconds 1050
        if ([IO.File]::ReadAllText($daily) -cne ($initial+'上海🍃')) {throw 'Wrong IME commit or navigation while composing'}
        Write-Output 'PASS: marked input, no premature writes, date-switch guard, UTF-16 commit and CRLF header'
    } else {
        Send-JournalText '上海'
        Start-Sleep -Milliseconds 1050
        if ([IO.File]::ReadAllText($daily) -cne ($initial+'上海')) {throw 'Chinese input did not save'}
    }
    for ($i=0; $i -lt $displays.Count; $i++) {
        [Smoke.DesktopProbe]::Resize($hwnd,860,520,$displays[$i])
        Start-Sleep -Milliseconds 450
        $dpi = [Smoke.DesktopProbe]::GetDpiForWindow($hwnd)
        if ($dpi -lt 80) {throw 'DPI unavailable'}
        Write-Output "Display $($i+1) window DPI $dpi"
        if ($Screenshot) {
            Save-JournalScreenshot "compact-$i.png"
            Send-JournalKey 0x7e
            Save-JournalScreenshot "compact-settings-$i.png"
            Send-JournalKey 0x1b
        }
        [Smoke.DesktopProbe]::Resize($hwnd,1180,760,$displays[$i])
        Start-Sleep -Milliseconds 350
    }
    Send-JournalText '春日'
    $before = [IO.File]::ReadAllText($daily)
    $outside = $before + '在外部编辑'
    [IO.File]::WriteAllText($daily,$outside)
    Start-Sleep -Milliseconds 1200
    if ([IO.File]::ReadAllText($daily) -cne $outside) {throw 'Lost external edit'}
    $snapshots = @(Get-ChildItem -LiteralPath (Join-Path $configDir 'recovery') -Filter '*.json' -File)
    if ($snapshots.Count -ne 1) {throw 'Unsaved conflict has no recovery snapshot'}
    if ($Screenshot) {
        Save-JournalScreenshot 'external-conflict.png'
        Send-JournalKey 0x87 # Resolve by saving a separate copy.
        $copies = @(Get-IndependentEntries $dayFolder)
        if ($copies.Count -ne 1 -or (Read-Journal $copies[0].FullName).Body -cne "# 今日手记`r`n上海🍃春日") {
            throw 'Separate conflict copy lost the edited buffer'
        }
        if ([IO.File]::ReadAllText($daily) -cne $outside) {throw 'Conflict copy changed original'}
    } else {
        # Simulate the original owner reverting the staged external edit. Closing will retry save.
        [IO.File]::WriteAllText($daily,$before)
    }
}
if (@(Get-ChildItem -LiteralPath (Join-Path $configDir 'recovery') -Filter '*.json' -File).Count) {throw 'Stale checkpoint after conflict resolution'}
if (-not $Screenshot -and [IO.File]::ReadAllText($daily) -cne ($initial+'上海春日')) {throw 'Close retry failed'}
Write-Output "PASS: $folder (portable hotkey lifecycle, resize, external conflict, checkpoint cleanup)"
