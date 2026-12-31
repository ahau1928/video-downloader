#requires -Version 7.4
# Package the two locally built installers for GitHub Releases. No network access.
param([string]$SigningDirectory=(Join-Path $env:LOCALAPPDATA 'VideoDownloaderSigning'))
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$config = Get-Content -LiteralPath (Join-Path $root 'src-tauri/tauri.conf.json') -Raw -Encoding utf8 | ConvertFrom-Json
$version = $config.version
if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Expected a stable version' }
$src = Join-Path $root 'src-tauri/target/release/bundle/nsis'
$dest = Join-Path $root "release/$version"
$releaseUrl = "https://github.com/ahau1928/video-downloader/releases/download/v$version"
$summary = Join-Path $root "docs/release-$version.md"
$notes = @((Get-Content -LiteralPath $summary -Encoding utf8) | Where-Object { $_ -match '^- ' })
if (!$notes.Count) { throw 'The release notes must include a bulleted summary' }
$public = [IO.File]::ReadAllText((Join-Path $SigningDirectory 'release.pub')).Trim()
if ($config.plugins.updater.pubkey -cne $public -or !$config.plugins.updater.requireSignedVersion) {
    throw 'Signing key or updater configuration does not match the application'
}
$cli = Join-Path $root 'node_modules/@tauri-apps/cli/tauri.js'
[void][IO.Directory]::CreateDirectory($dest)
$platforms = [ordered]@{}
$checksums = @()
foreach ($kind in @('setup','upgrade')) {
    $name = "video-downloader_${version}_x64-$kind.exe"
    $file = Join-Path $dest $name
    $installer = Join-Path $src "$($config.productName)_${version}_x64-$kind.exe"
    $info = (Get-Item -LiteralPath $installer).VersionInfo
    if ($info.ProductVersion -notin @($version, "$version.0")) { throw "Incorrect installer version for $kind" }
    Copy-Item -LiteralPath $installer -Destination $file -Force
    $sealed = [IO.File]::ReadAllBytes((Join-Path $SigningDirectory 'release.dpapi'))
    $bytes = [Security.Cryptography.ProtectedData]::Unprotect($sealed, $null, [Security.Cryptography.DataProtectionScope]::CurrentUser)
    $previous = @{}
    foreach ($var in 'TAURI_SIGNING_PRIVATE_KEY','TAURI_SIGNING_PRIVATE_KEY_PASSWORD','TAURI_SIGNING_PRIVATE_KEY_PATH') {
        $previous[$var]=[Environment]::GetEnvironmentVariable($var,'Process')
    }
    try {
        $env:TAURI_SIGNING_PRIVATE_KEY = [Text.Encoding]::UTF8.GetString($bytes).Trim()
        $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = ''
        $env:TAURI_SIGNING_PRIVATE_KEY_PATH = $null
        $null = & node $cli signer sign --app-version $version $file 2>&1
        if ($LASTEXITCODE) { throw "Signing failed for $kind" }
    } finally {
        foreach ($var in $previous.Keys) { [Environment]::SetEnvironmentVariable($var,$previous[$var],'Process') }
        [Array]::Clear($bytes)
    }
    $signature = [IO.File]::ReadAllText("$file.sig").Trim()
    $comment = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($signature))
    if (!$comment.Contains("`tversion:$version")) { throw 'Missing signed version' }
    $target = if ($kind -eq 'upgrade') {'windows-x86_64-light'} else {'windows-x86_64'}
    $platforms[$target] = [ordered]@{ signature=$signature; url="$releaseUrl/$name"; size=(Get-Item -LiteralPath $file).Length }
    $checksums += (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash + '  ' + $name
    Write-Output "Signed $name"
}
$doc = [ordered]@{
    version=$version
    notes=$notes -join [char]10
    pub_date=[DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ')
    platforms=$platforms
}
$doc | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $dest 'latest.json') -Encoding utf8NoBOM
Copy-Item -LiteralPath $summary -Destination (Join-Path $dest '更新说明.md') -Force
$checksums | Set-Content -LiteralPath (Join-Path $dest 'SHA256.txt') -Encoding utf8NoBOM
Write-Output "Ready for local testing in $dest"
