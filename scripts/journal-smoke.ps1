# Use -Screenshot for the visual-test build. All native events target the isolated app.
param(
    [string] $Executable = (Join-Path $PSScriptRoot '../target/debug/ChronoFolio.exe'),
    [switch] $Screenshot,
    [switch] $SearchOnly
)

$ErrorActionPreference = 'Stop'
$target = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../target'))
$targetInfo = [IO.Directory]::CreateDirectory($target)
if ($targetInfo.Attributes -band [IO.FileAttributes]::ReparsePoint) {
    throw "The smoke target directory must be local: $target"
}
if (!(Test-Path -LiteralPath $Executable -PathType Leaf)) { throw "Executable not found: $Executable" }
$sourceExecutable = (Resolve-Path -LiteralPath $Executable).ProviderPath
$sourceImage = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../crates/chronofolio-desktop/assets/lake.jpg')).ProviderPath
$folder = Join-Path $target ("smoke-journal-" + [guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $folder
$exe = Join-Path $folder 'ChronoFolio.exe'
$photo = Join-Path $folder '湖面晨光.jpg'
Copy-Item -LiteralPath $sourceExecutable -Destination $exe
Copy-Item -LiteralPath $sourceImage -Destination $photo
$data = New-Item -ItemType Directory -Path (Join-Path $folder 'data')
$config = [IO.Directory]::CreateDirectory((Join-Path $data.FullName '.chronofolio'))
[IO.File]::WriteAllText((Join-Path $config.FullName 'settings.toml'), "hotkey_enabled = false`nautosave_ms = 0`n")

. (Join-Path $PSScriptRoot 'window-tools.ps1')

$crlf = "`r`n"
$culture = [Globalization.CultureInfo]::InvariantCulture
$today = [DateTime]::Today
$walkDay = $today.AddDays(-2)
if ($walkDay.Month -eq 2 -and $walkDay.Day -eq 29) { $walkDay = $walkDay.AddDays(-1) }
$previewTask = '挑一张适合做封面的照片'
$boardTask = '绘制下次散步的路线'
$query = '银纹'

function Get-DayFolder([DateTime] $Date) {
    Join-Path $data.FullName ('entries/' + $Date.ToString('yyyy/MM/dd', $culture))
}

function Write-JournalFixture(
    [DateTime] $Date,
    [string] $Name,
    [string] $Clock,
    [string] $Tags,
    [string] $Body
) {
    $dayFolder = [IO.Directory]::CreateDirectory((Get-DayFolder $Date))
    $path = Join-Path $dayFolder.FullName $Name
    $header = @(
        '---'
        "time: '$Clock'"
        "notebook: 'default'"
        "tags: [$Tags]"
        '# 保留当天记录的来源注释'
        '---'
        ''
    ) -join $crlf
    [IO.File]::WriteAllText($path, $header + $Body)
    [pscustomobject]@{ Path = $path; FrontMatter = $header; Body = $Body }
}

function Write-MoodFixture([DateTime] $Date, [int] $Mood) {
    $dayFolder = [IO.Directory]::CreateDirectory((Get-DayFolder $Date))
    [IO.File]::WriteAllText((Join-Path $dayFolder.FullName 'day.toml'), "mood = $Mood$crlf")
}

function Wait-JournalCheck([string] $Description, [scriptblock] $Condition, [int] $RetryKey = 0) {
    for ($attempt = 0; $attempt -lt 22; $attempt++) {
        if (& $Condition) { return }
        if ($p.HasExited) { throw "Staged journal exited during $Description. See $folder/stderr.txt" }
        if ($RetryKey) { Send-JournalKey $RetryKey }
        else { Start-Sleep -Milliseconds 150 }
    }
    throw "Did not observe $Description. See $folder/stderr.txt"
}

function Assert-ExactRecord($Record, [string] $Body) {
    $saved = Read-Journal $Record.Path
    if ($saved.FrontMatter -cne $Record.FrontMatter -or $saved.Body -cne $Body) {
        throw "Unexpected Markdown or front matter change: $($Record.Path)"
    }
}

$todayLines = @(
    '# 湖畔晨记'
    ''
    '晨雾散开时，湖边的栈道有了阳光。'
    ''
    "- [ ] $previewTask"
    '- [X] 把随身相机充满电'
    ''
    ''
)
$daily = Write-JournalFixture $today 'daily.md' '08:14:22' '生活, 湖畔' ($todayLines -join $crlf)
Write-MoodFixture $today 5

$walkLines = @(
    '# 湖岸散步手记'
    ''
    '从北岸出发，沿旧码头走到野鸭常停的水湾。'
    ''
    '转弯处的浅水里，细长的银纹一直贴着岸边。'
    ''
    "- [ ] $boardTask"
    '- [ ] 找一本辨认候鸟的图鉴'
    '- [x] 保存码头位置'
)
$walk = Write-JournalFixture $walkDay '154200-e732f58a-d2c8-450f-bc23-33b3531ac1c4.md' '15:42:00' '散步, 观察' ($walkLines -join $crlf)
Write-MoodFixture $walkDay 4

$prior = @(
    @{ Date = $walkDay.AddYears(-1); Title = '旧码头的长椅'; Excerpt = '薄雾里只听见船桨划水声，带回一片金黄的叶子。'; Mood = 4 }
    @{ Date = $walkDay.AddYears(-2); Title = '第一次绕湖'; Excerpt = '沿着芦苇小径走了一圈，在南岸吃完带来的橘子。'; Mood = 3 }
)
foreach ($memory in $prior) {
    $null = Write-JournalFixture $memory.Date 'daily.md' '11:20:00' '生活, 湖畔' ("# $($memory.Title)$crlf$crlf$($memory.Excerpt)")
    Write-MoodFixture $memory.Date $memory.Mood
}

$seasons = @(
    @{ Month = 2; Title = '窗台上的白茶'; Excerpt = '雪落到小院里，读完了搁置很久的一本散文。'; Mood = 3 }
    @{ Month = 4; Title = '赶早集'; Excerpt = '买了青梅与新竹笋，沿着街角闻见刚出炉的面包香。'; Mood = 5 }
    @{ Month = 6; Title = '雨停后的露台'; Excerpt = '叶子上还挂着水珠，傍晚听完了那张爵士唱片。'; Mood = 4 }
    @{ Month = 8; Title = '夏日的信'; Excerpt = '从小城寄出一张明信片，背面画了河堤和树荫。'; Mood = 2 }
    @{ Month = 10; Title = '秋风里的桂花'; Excerpt = '回家路上绕过老街，停了一会儿看夕阳照亮屋檐。'; Mood = 4 }
)
foreach ($season in $seasons) {
    $date = [DateTime]::new($today.Year, $season.Month, 8)
    if ($date -ge $today -or $date -eq $walkDay) { continue }
    $null = Write-JournalFixture $date 'daily.md' '18:30:00' '生活, 四季' ("# $($season.Title)$crlf$crlf$($season.Excerpt)")
    Write-MoodFixture $date $season.Mood
}

$assets = Join-Path (Get-DayFolder $today) 'assets'
$jumpProof = Join-Path $folder 'jump.proof'
$yearProof = Join-Path $folder 'year.proof'
$searchProof = Join-Path $folder 'search.proof'
$expectedWalk = $walk.Body.Replace("- [ ] $boardTask", "- [x] $boardTask")

if (-not $Screenshot -or $SearchOnly) {
    Invoke-JournalWindow {
        Send-JournalKey 0x72
        Send-JournalText $query
        Send-JournalKey 0x0D
        Start-Sleep -Milliseconds 650
        Send-JournalText '涟漪'
        if ($Screenshot) { Save-JournalScreenshot 'journal-replaced.png' }
    }
    Assert-ExactRecord $walk ($walk.Body.Replace($query,'涟漪'))
    Assert-ExactRecord $daily $daily.Body
    Invoke-JournalWindow {
        Send-JournalKey 0x72
        # Submit before the 140 ms debounce finishes. Do not force a paint with F9.
        Send-JournalText '涟漪' -SettleMilliseconds 0
        Send-JournalKey 0x0D
        Start-Sleep -Milliseconds 850
        Send-JournalText $query
        if ($Screenshot) { Save-JournalScreenshot 'journal-pending.png' }
    }
    Assert-ExactRecord $walk $walk.Body
    Assert-ExactRecord $daily $daily.Body
    Write-Output "PASS: $folder (ready and pending search, Enter selection, exact CRLF document and source-only edit)"
    return
}

Invoke-JournalWindow {
    Save-JournalScreenshot 'journal-main.png'
    Send-JournalKey 0x81 # F18 dispatches the real Ctrl+Shift+E.
    Send-JournalKey 0x81 # Import the staged photograph through the attachment handler.
    Wait-JournalCheck 'the managed lake photograph' {
        (Test-Path -LiteralPath $assets -PathType Container) -and
            (@(Get-ChildItem -LiteralPath $assets -File -Filter '*.jpg').Count -eq 1)
    }
    Wait-JournalCheck 'the split preview task and attachment saved by Ctrl+S' {
        $saved = (Read-Journal $daily.Path).Body
        $saved.Contains("- [x] $previewTask") -and $saved.Contains('![湖面晨光.jpg](assets/')
    } 0x81
    $imported = @(Get-ChildItem -LiteralPath $assets -File)
    if ($imported.Count -ne 1 -or $imported[0].Name -cnotmatch '^[a-f0-9-]{36}\.jpg$' -or
        (Get-FileHash -LiteralPath $imported[0].FullName).Hash -cne (Get-FileHash -LiteralPath $photo).Hash) {
        throw 'Attachment import did not preserve a single managed image with identical bytes'
    }
    $link = "![湖面晨光.jpg](assets/$($imported[0].Name))"
    $expectedToday = $daily.Body.Replace("- [ ] $previewTask", "- [x] $previewTask") + $link
    Assert-ExactRecord $daily $expectedToday
    if ($Screenshot) { Save-JournalScreenshot 'journal-split.png' }

    Send-JournalKey 0x82 # F19 dispatches the real Ctrl+Shift+T.
    if ($Screenshot) { Save-JournalScreenshot 'journal-tasks.png' }
    Wait-JournalCheck 'task toggle and a cross-date jump to its exact marker' {
        Test-Path -LiteralPath $jumpProof -PathType Leaf
    } 0x82
    Assert-ExactRecord $walk $expectedWalk
    Assert-ExactRecord $daily $expectedToday

    Send-JournalKey 0x83 # F20 dispatches the real Ctrl+Shift+R.
    if ($Screenshot) { Save-JournalScreenshot 'journal-review.png' }
    Send-JournalKey 0x83 # Select the annual view and verify anniversary and year data.
    Wait-JournalCheck 'the annual review data' { Test-Path -LiteralPath $yearProof -PathType Leaf }
    if ($Screenshot) { Save-JournalScreenshot 'journal-review-year.png' }
    Send-JournalKey 0x1B

    Send-JournalKey 0x72 # F3 uses the normal search binding.
    Send-JournalText $query
    Wait-JournalCheck 'the literal Chinese body-only search match' {
        Test-Path -LiteralPath $searchProof -PathType Leaf
    } 0x7D
    if ($Screenshot) { Save-JournalScreenshot 'journal-search.png' }
    Send-JournalKey 0x0d # Enter opens the first match and selects the matched text.
    Wait-JournalCheck 'selection of the exact search text in the original article' {
        Test-Path -LiteralPath (Join-Path $folder 'located.proof') -PathType Leaf
    } 0x7D
    Send-JournalKey 0x82
    Wait-JournalCheck 'the same source on the task board' {
        Test-Path -LiteralPath (Join-Path $folder 'ready.proof') -PathType Leaf
    } 0x7D
    $before = [IO.File]::ReadAllBytes($walk.Path)
    try {
        [IO.File]::WriteAllText($walk.Path, '外部文件缺少有效的文件头')
        Wait-JournalCheck 'a stale jump keeping the task board and selection intact' {
            Test-Path -LiteralPath (Join-Path $folder 'stale.proof') -PathType Leaf
        } 0x7D
    } finally {
        [IO.File]::WriteAllBytes($walk.Path, $before)
    }
    Assert-ExactRecord $walk $expectedWalk
    Assert-ExactRecord $daily $expectedToday
}

Write-Output "PASS: $folder (split preview, exact CRLF, Unicode image import, task toggle, jump and stale source, anniversary and year review, Chinese full-text search)"
