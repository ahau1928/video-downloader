param([switch]$Refresh,[string]$Proxy='')
$ErrorActionPreference='Stop'
$project=Split-Path $PSScriptRoot -Parent
$store=Join-Path $project 'src-tauri/resources/tool-store'
if($Refresh){
    & "$PSScriptRoot/fetch-tools.ps1" -Destination $store -Proxy $Proxy
    if(!$?){throw 'Tool download failed'}
}

# Build the shipped tree from verified archives, never by merging two PyInstaller
# runtimes. Old Python DLLs and libraries must not leak into a new distribution.
$manifest=Get-Content -LiteralPath (Join-Path $store 'active.json') -Raw -Encoding UTF8 | ConvertFrom-Json
$bin=Join-Path $project 'src-tauri/resources/bin'
$stage=Join-Path $store ('bundle-'+[guid]::NewGuid().ToString('N'))
$payload=Join-Path $stage 'bin'
$null=New-Item -ItemType Directory -Path $payload -Force
Add-Type -AssemblyName System.IO.Compression.FileSystem
foreach($name in @('yt-dlp','ffmpeg','deno')){
    $entry=$manifest.$name
    if(!$entry -or $entry.directory -notmatch '^[a-zA-Z0-9_-][a-zA-Z0-9._-]+$'){throw "Missing or invalid manifest: $name"}
    $zip=Join-Path (Join-Path $store $entry.directory) 'package.zip'
    if((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $entry.sha256){throw "Cached ZIP failed verification: $name"}
    if($name -eq 'yt-dlp'){
        [IO.Compression.ZipFile]::ExtractToDirectory($zip,$payload)
        foreach($required in @('_internal/base_library.zip','_internal/yt_dlp_ejs/yt/solver/core.min.js','_internal/yt_dlp_ejs/yt/solver/lib.min.js')){
            if(!(Test-Path -LiteralPath (Join-Path $payload $required) -PathType Leaf)){throw "Incomplete yt-dlp runtime: $required"}
        }
        continue
    }
    $archive=[IO.Compression.ZipFile]::OpenRead($zip)
    try {
        $files=if($name -eq 'ffmpeg'){@('ffmpeg.exe','ffprobe.exe','LICENSE')}else{@('deno.exe')}
        foreach($file in $files){
            $matched=@($archive.Entries | Where-Object Name -CEQ $file)
            if($matched.Count -ne 1){throw "Expected one $file in $name"}
            $dest=if($file -eq 'LICENSE'){'LICENSE-FFmpeg.txt'}else{$file}
            [IO.Compression.ZipFileExtensions]::ExtractToFile($matched[0],(Join-Path $payload $dest))
        }
    } finally { $archive.Dispose() }
}
$versions=@{}
foreach($name in @('yt-dlp','ffmpeg','ffprobe','deno')){
    $key=if($name -eq 'ffprobe'){'ffmpeg'}else{$name}
    $versionArg=if($key -eq 'ffmpeg'){'-version'}else{'--version'}
    $versionText=& (Join-Path $payload "$name.exe") $versionArg
    if($LASTEXITCODE -ne 0){throw "Failed to validate $name"}
    $first=($versionText | Select-Object -First 1).Trim()
    $versions[$name]=$first
    $want=[regex]::Escape($manifest.$key.version.TrimStart('v'))
    $pattern=switch($key){
        'ffmpeg' {"^$name version $want(?:-|\s|$)"}
        'deno' {"^deno $want(?:\s|$)"}
        'yt-dlp' {"^$want$"}
    }
    if($first -notmatch $pattern){throw "Version mismatch for $name"}
    Write-Output $first
}
if(($versions.ffmpeg -split '\s+')[2] -cne ($versions.ffprobe -split '\s+')[2]){throw 'Mismatched FFmpeg and FFprobe builds'}
$utf8=New-Object Text.UTF8Encoding($false)
# The app refers to the shipped copies by the same constant on every machine.
foreach($entry in $manifest.PSObject.Properties){$entry.Value.directory='@bundled'}
[IO.File]::WriteAllText((Join-Path $payload 'bundled-tools.json'),($manifest | ConvertTo-Json -Depth 6),$utf8)
$checksums=Get-ChildItem -LiteralPath $payload -Filter '*.exe' | Sort-Object Name | ForEach-Object {
    [pscustomobject]@{file=$_.Name;bytes=$_.Length;sha256=(Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash}
}
[IO.File]::WriteAllText((Join-Path $payload 'checksums.json'),($checksums | ConvertTo-Json),$utf8)
$notices=Get-Content -LiteralPath (Join-Path $PSScriptRoot 'tool-notices.txt') -Raw -Encoding UTF8
$notices=$notices.Replace('{yt-dlp}',$manifest.'yt-dlp'.version).Replace('{ffmpeg}',$manifest.ffmpeg.version).Replace('{deno}',$manifest.deno.version.TrimStart('v'))
[IO.File]::WriteAllText((Join-Path $payload 'THIRD-PARTY-NOTICES.txt'),$notices,$utf8)

# Only swap our own dedicated resources/bin directory. Keep any previous build
# in the ignored cache until the new one has been put in place.
$base=[IO.Path]::GetFullPath((Join-Path $project 'src-tauri/resources'))
$old=Join-Path $stage 'previous'
foreach($dir in @($base,$store,$stage,$payload,$bin)){
    if((Test-Path -LiteralPath $dir) -and ((Get-Item -LiteralPath $dir -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)){
        throw 'Cannot replace a linked resource directory'
    }
}
if((Split-Path $bin -Parent) -ne $base -or (Split-Path $stage -Parent) -ne $store){throw 'Unexpected bundle directory'}
if(Test-Path -LiteralPath $bin){[IO.Directory]::Move($bin,$old)}
try { [IO.Directory]::Move($payload,$bin) }
catch {
    if((Test-Path -LiteralPath $old) -and !(Test-Path -LiteralPath $bin)){[IO.Directory]::Move($old,$bin)}
    throw
}
Copy-Item -LiteralPath "$PSScriptRoot/fetch-tools.ps1" -Destination (Join-Path $base 'fetch-tools.ps1') -Force
