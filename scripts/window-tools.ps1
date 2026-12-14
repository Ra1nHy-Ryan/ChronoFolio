# Shared helpers for isolated native UI checks. All events target windows of the test process.
function Read-Journal([string] $path) {
    $text = [IO.File]::ReadAllText($path)
    $frontMatter = [regex]::Match($text, '(?ms)\A---\r?\n.*?^---\r?\n')
    if (!$frontMatter.Success) { throw "Missing YAML front matter: $path" }
    [pscustomobject]@{
        FrontMatter = $frontMatter.Value
        Body = $text.Substring($frontMatter.Length)
    }
}

if (-not ('Smoke.FolioWindow' -as [type])) {
    Add-Type -Name FolioWindow -Namespace Smoke -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("user32.dll", CharSet=System.Runtime.InteropServices.CharSet.Unicode)]
public static extern bool PostMessage(IntPtr hwnd, uint msg, UIntPtr wParam, IntPtr lParam);
public delegate bool Callback(IntPtr h, IntPtr arg);
[System.Runtime.InteropServices.DllImport("user32.dll")]
static extern bool EnumThreadWindows(uint id, Callback callback, IntPtr arg);
[System.Runtime.InteropServices.DllImport("user32.dll",CharSet=System.Runtime.InteropServices.CharSet.Unicode)]
static extern int GetWindowText(IntPtr h,System.Text.StringBuilder s,int max);
public static IntPtr[] Find(uint id,string expectedTitle){
    var found=new System.Collections.Generic.List<IntPtr>();
    EnumThreadWindows(id,(h,a)=>{
        var title=new System.Text.StringBuilder(256);
        GetWindowText(h,title,256);
        if(title.ToString()==expectedTitle) found.Add(h);
        return true;
    },IntPtr.Zero);
    return found.ToArray();
}
'@
}
function Get-JournalWindows([Diagnostics.Process] $Process, [string] $Title) {
    $Process.Refresh()
    if (!$Process.HasExited) {
        foreach ($thread in $Process.Threads) { [Smoke.FolioWindow]::Find($thread.Id, $Title) }
    }
}
function Send-JournalKey([int] $Key, [IntPtr] $Handle = $hwnd) {
    if (![Smoke.FolioWindow]::PostMessage($Handle,0x100,[uint32]$Key,1) -or
        ![Smoke.FolioWindow]::PostMessage($Handle,0x101,[uint32]$Key,1)) {
        throw ('Key post failed: 0x{0:X2}' -f $Key)
    }
    Start-Sleep -Milliseconds 300
}
function Send-JournalText([string] $Text, [IntPtr] $Handle = $hwnd, [int] $SettleMilliseconds = 250) {
    foreach ($letter in $Text.ToCharArray()) {
        if (![Smoke.FolioWindow]::PostMessage($Handle,0x102,[uint32]$letter,1)) {throw 'WM_CHAR failed'}
    }
    if ($SettleMilliseconds -gt 0) { Start-Sleep -Milliseconds $SettleMilliseconds }
}
function Save-JournalScreenshot([string] $Name, [IntPtr] $Handle = $hwnd, [string] $SourceName = 'native-test.png') {
    $image = Join-Path $data.FullName $SourceName
    if (Test-Path -LiteralPath $image) { throw "Screenshot target already exists: $image" }
    Send-JournalKey 0x78 $Handle # F9 renders the target window to a PNG.
    $ending = [byte[]]::new(12)
    for ($i = 0; $i -lt 50; $i++) {
        Start-Sleep -Milliseconds 100
        if (!(Test-Path -LiteralPath $image -PathType Leaf)) { continue }
        try {
            $stream = [IO.File]::Open($image, 'Open', 'Read', 'None')
            try {
                if ($stream.Length -le $ending.Length) { continue }
                $null = $stream.Seek(-$ending.Length, 'End')
                # A complete PNG ends with the zero-length IEND chunk and its CRC.
                if ($stream.Read($ending, 0, $ending.Length) -eq $ending.Length -and
                    [Convert]::ToHexString($ending) -ceq '0000000049454E44AE426082') { break }
            } finally { $stream.Dispose() }
        } catch [IO.IOException] { continue }
    }
    if ($i -eq 50) { throw "Screenshot did not finish: $image" }
    if ($Name -cne $SourceName) {
        $destination = Join-Path $data.FullName $Name
        Move-Item -LiteralPath $image -Destination $destination
        $image = $destination
    }
    Write-Output "Screenshot: $image"
}
function Invoke-JournalWindow([scriptblock] $Scenario, [string] $Title = 'ChronoFolio') {
    $hwnd = $null
    $p = Start-Process -FilePath $exe -WorkingDirectory $target -WindowStyle Hidden -PassThru -RedirectStandardError (Join-Path $folder 'stderr.txt')
    try {
        for ($i=0; $i -lt 100; $i++) {
            Start-Sleep -Milliseconds 100
            $p.Refresh()
            if ($p.HasExited) {
                Get-Content (Join-Path $folder 'stderr.txt')
                throw "Unexpected exit: $($p.ExitCode)"
            }
            $hwnd = Get-JournalWindows $p $Title | Select-Object -First 1
            if ($hwnd) { break }
        }
        if (!$hwnd) {throw "Window missing in $folder"}
        Start-Sleep -Milliseconds 500
        $children = @(Get-CimInstance Win32_Process -Filter "ParentProcessId=$($p.Id)")
        if ($children.Count) {throw "Unexpected children: $($children.Name)"}
        & $Scenario
    } finally {
        if (!$p.HasExited) {
            if ($hwnd) { $null = [Smoke.FolioWindow]::PostMessage($hwnd, 0x10, 0, 0) }
            if (!$p.WaitForExit(5000)) {throw "App failed to close: $($p.Id)"}
        }
    }
    if ($p.ExitCode -ne 0) {throw "Exit code $($p.ExitCode)"}
    Write-Output "PID $($p.Id) exited cleanly. No children at sampling."
}

function Get-IndependentEntries([string] $Path) {
    if (Test-Path -LiteralPath $Path -PathType Container) {
        Get-ChildItem -LiteralPath $Path -Filter '*.md' -File | Where-Object { $_.Name -ne 'daily.md' }
    }
}

function Open-QuickWindow {
    Send-JournalKey 0x7B # F12 opens the quick window from the main window.
    for ($attempt = 0; $attempt -lt 20; $attempt++) {
        $windows = @(Get-JournalWindows $p $quickTitle)
        if ($windows.Count -eq 1) { return $windows[0] }
        if ($windows.Count -gt 1) { throw 'F12 opened duplicate quick windows' }
        Start-Sleep -Milliseconds 100
    }
    throw 'F12 did not open a quick window'
}
