$ErrorActionPreference='Stop'
$scriptPath=Join-Path $PSScriptRoot 'fetch-tools.ps1'
$tokens=$null;$errors=$null
$ast=[Management.Automation.Language.Parser]::ParseFile($scriptPath,[ref]$tokens,[ref]$errors)
if($errors.Count){throw ($errors | Out-String)}
# Exercise the production checksum functions without invoking network or tool installation.
foreach($name in @('Hash','CheckHash','Get-ToolVersion','Get-ToolChange')){
    $definition=$ast.Find({param($node) $node -is [Management.Automation.Language.FunctionDefinitionAst] -and $node.Name -eq $name},$true)
    . ([scriptblock]::Create($definition.Extent.Text))
}
$dir=Join-Path (Split-Path $PSScriptRoot -Parent) '.review/updater-test'
New-Item -ItemType Directory -Force -Path $dir | Out-Null
$file=Join-Path $dir 'payload.bin'
[IO.File]::WriteAllText($file,'verified component')
$expected=Hash $file
CheckHash $file $expected
[IO.File]::WriteAllText($file,'corrupted component')
$rejected=$false
try{CheckHash $file $expected}catch{$rejected=$true}
if(!$rejected){throw 'Corrupt payload was accepted'}
'PASS: matching SHA256 accepted; corrupted payload rejected; updater PowerShell syntax valid'

$bundled=Join-Path (Split-Path $PSScriptRoot -Parent) 'src-tauri/resources/fetch-tools.ps1'
if((Hash $scriptPath) -ne (Hash $bundled)){throw 'Bundled and source update scripts differ'}
foreach ($case in @(
    @('ffmpeg','9.1','9.0.1',$false,$true),
    @('ffmpeg','9.1.0','9.1',$false,$true),
    @('ffmpeg','9.9','9.10',$true,$true),
    @('ffmpeg','N-120000-git','10.0',$false,$false),
    @('deno','v2.9.10','v2.9.6',$false,$true),
    @('deno','2.9.10','v2.9.10',$false,$true),
    @('deno','2.9.6','v2.9.10',$true,$true),
    @('deno','v2.9.6','v3.0.0-beta',$false,$false),
    @('yt-dlp','2026.12.12','2026.08.19',$false,$true),
    @('yt-dlp','2026.09.01','2026.10.01',$true,$true),
    @('yt-dlp','2026.09.01.1','2026.09.01',$false,$true),
    @('yt-dlp','nightly','2026.11.01',$false,$false),
    @('yt-dlp','','2026.11.01',$true,$true)
)){
    $decision=Get-ToolChange $case[0] $case[1] $case[2]
    if($decision.available -ne $case[3] -or $decision.comparable -ne $case[4]){throw "Invalid version decision: $case"}
}
'PASS: 13 tool-specific numerical version comparisons, unknown builds preserved'

# Exercise the production update loop with mock upstream metadata. The request
# stub fails on any attempt to download a binary or make a real network call.
$request=$ast.Find({param($node) $node -is [Management.Automation.Language.FunctionDefinitionAst] -and $node.Name -eq 'Request'},$true)
$stub=@'
function Request([string]$url, [string]$out='') {
    if ($out) {throw 'Unexpected download of an older version'}
    if ($url -like '*/release-version'){return '9.0.1'}
    if ($url -like '*.sha256'){return ('a' * 64)}
    if ($url -like 'https://github.com/yt-dlp/yt-dlp/releases/*'){
        $repo='yt-dlp/yt-dlp'; $tag='2026.08.19'; $asset='yt-dlp_win.zip'
    } elseif ($url -like 'https://github.com/denoland/deno/releases/*'){
        $repo='denoland/deno'; $tag='v2.9.6'; $asset='deno-x86_64-pc-windows-msvc.zip'
    } else { throw "Unexpected request $url" }
    if ($url -like '*/releases/latest'){return "<a href='/$repo/releases/tag/$tag'>Release</a>".Replace("'",'"')}
    if ($url -like '*/releases/expanded_assets/*'){
        return ('<li><a href="/'+$repo+'/releases/download/'+$tag+'/'+$asset+'">ZIP</a>sha256:'+('a' * 64)+'</li>')
    }
    throw "Unexpected request $url"
}
'@
$sandbox=Join-Path $dir ('versions-'+[guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $sandbox | Out-Null
$record=Join-Path $sandbox 'active.json'
[IO.File]::WriteAllText($record,'{"ffmpeg":{"version":"9.1","directory":"ffmpeg-9.1"},"deno":{"version":"v2.9.10","directory":"deno-current"},"yt-dlp":{"version":"2026.12.12","directory":"yt-dlp-current"}}')
$before=Hash $record
$mock=[scriptblock]::Create($ast.Extent.Text.Replace($request.Extent.Text,$stub))
$rows=& $mock -Destination $sandbox -Only all -PrepareOnly | ConvertFrom-Json
if($rows.Count -ne 3 -or (Hash $record) -ne $before -or (Test-Path (Join-Path $sandbox 'pending.json'))){throw 'Downgrade touched active or pending state'}
foreach ($row in $rows) {
    if($row.updated -or $row.available -or !$row.comparable){throw "Invalid result for $($row.name)"}
}
'PASS: update loop refuses older FFmpeg, yt-dlp and Deno releases and preserves the active manifest'
