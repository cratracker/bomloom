$ErrorActionPreference = 'Stop'
$root = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString())
$env:BOMLOOM_TEST_BASE_URL = ([uri]::new($root, [UriKind]::Absolute)).AbsoluteUri
$env:BOMLOOM_INSTALL_DIR = Join-Path $root 'custom bin'
$env:BOMLOOM_VERSION = $null
$env:BOMLOOM_PINNED_SUMS = $null
$dest = Join-Path $env:BOMLOOM_INSTALL_DIR 'bomloom.exe'
$installer = Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot '../install.ps1')
function Assert-Rejected {
    $rejected = $false
    try { Invoke-Expression $installer } catch { $rejected = $true }
    if (!$rejected -or [IO.File]::ReadAllText($dest) -ne 'previous version') {
        throw 'Invalid release was accepted or modified the installation.'
    }
}
try {
    $release = Join-Path $root 'latest/download'
    [void][IO.Directory]::CreateDirectory($release)
    $name = 'bomloom-x86_64-pc-windows-msvc.zip'
    $binary = Join-Path $root 'bomloom.exe'
    [IO.File]::WriteAllText($binary, 'test binary')
    $zip = Join-Path $release $name
    Compress-Archive -LiteralPath $binary -DestinationPath $zip
    $sum = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
    $line = "$sum  $name"
    Set-Content -LiteralPath (Join-Path $release 'SHA256SUMS') -Value $line
    Invoke-Expression $installer
    if ([IO.File]::ReadAllText($dest) -ne 'test binary') { throw 'Latest failed.' }

    $env:BOMLOOM_VERSION = 'v0.1.0'
    [void][IO.Directory]::CreateDirectory((Join-Path $root 'download'))
    $pinned = Join-Path $root 'download/v0.1.0'
    Move-Item -LiteralPath $release -Destination $pinned
    [IO.File]::WriteAllText($dest, 'previous version')
    Invoke-Expression $installer
    if ([IO.File]::ReadAllText($dest) -ne 'test binary') { throw 'Update failed.' }
    [IO.File]::WriteAllText($dest, 'previous version')
    $manifest = Join-Path $pinned 'SHA256SUMS'
    Remove-Item -LiteralPath $manifest
    Assert-Rejected
    $env:BOMLOOM_PINNED_SUMS = $line
    Invoke-Expression $installer
    if ([IO.File]::ReadAllText($dest) -ne 'test binary') { throw 'Pinned checksum failed.' }
    [IO.File]::WriteAllText($dest, 'previous version')
    Set-Content -LiteralPath $manifest -Value $line
    $env:BOMLOOM_PINNED_SUMS = "invalid  $name"
    Assert-Rejected
    $env:BOMLOOM_PINNED_SUMS = ('0' * 64) + "  $name"
    Assert-Rejected
    $env:BOMLOOM_PINNED_SUMS = $null
    Set-Content -LiteralPath $manifest -Value "invalid  $name"
    Assert-Rejected
    Set-Content -LiteralPath $manifest -Value $line, $line
    Assert-Rejected
    Set-Content -LiteralPath $manifest -Value $line
    Add-Content -LiteralPath (Join-Path $pinned $name) -Value 'tampered'
    Assert-Rejected
} finally {
    Remove-Item -LiteralPath $root -Recurse -Force
}
