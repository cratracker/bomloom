# A child scope keeps preferences and variables local when invoked via iex.
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    $arch = $env:PROCESSOR_ARCHITEW6432
    if (!$arch) { $arch = $env:PROCESSOR_ARCHITECTURE }
    if ($env:OS -ne 'Windows_NT' -or $arch -ne 'AMD64') {
        throw 'This installer requires x86_64 Windows.'
    }

    $archive = 'bomloom-x86_64-pc-windows-msvc.zip'
    $base = 'https://github.com/cratracker/bomloom/releases'
    if ($env:BOMLOOM_TEST_BASE_URL) {
        $local = [uri]$env:BOMLOOM_TEST_BASE_URL
        if (!$local.IsFile -or $local.Host -or $local.IsUnc) {
            throw 'Expected a local file URL for testing.'
        }
        $base = $local.LocalPath
    }
    $version = $env:BOMLOOM_VERSION
    if (!$version -or $version -eq 'latest') {
        $url = "$base/latest/download"
    } elseif ($version -cmatch '\Av?([0-9][A-Za-z0-9._-]*)\z') {
        $url = "$base/download/v$($Matches[1])"
    } else {
        throw 'Expected a version such as v0.1.0.'
    }

    $dir = $env:BOMLOOM_INSTALL_DIR
    if (!$dir) { $dir = Join-Path $HOME '.local/bin' }
    $dir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($dir)
    $work = Join-Path $dir ('.bomloom.' + [guid]::NewGuid())
    [void][IO.Directory]::CreateDirectory($work)
    try {
        $files = @('SHA256SUMS', $archive)
        if ($env:BOMLOOM_PINNED_SUMS) {
            Set-Content -LiteralPath (Join-Path $work 'SHA256SUMS') -Value $env:BOMLOOM_PINNED_SUMS -Encoding ASCII
            $files = @($archive)
        }
        foreach ($name in $files) {
            $out = Join-Path $work $name
            if ($env:BOMLOOM_TEST_BASE_URL) {
                Copy-Item -LiteralPath "$url/$name" -Destination $out
            } elseif ($PSVersionTable.PSEdition -eq 'Desktop') {
                # Windows PowerShell 5.1 uses process-wide .NET TLS settings.
                $previous = [Net.ServicePointManager]::SecurityProtocol
                try {
                    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
                    Invoke-WebRequest -UseBasicParsing -Uri "$url/$name" -OutFile $out
                } finally {
                    [Net.ServicePointManager]::SecurityProtocol = $previous
                }
            } else {
                Invoke-WebRequest -UseBasicParsing -Uri "$url/$name" -OutFile $out
            }
        }
        $zip = Join-Path $work $archive
        $lines = @(Get-Content -LiteralPath (Join-Path $work 'SHA256SUMS') |
            Where-Object { ($_ -split '\s+')[1] -ceq $archive })
        $pattern = '\A([0-9a-f]{64})\s+' + [regex]::Escape($archive) + '\z'
        if ($lines.Count -ne 1 -or $lines[0] -cnotmatch $pattern) {
            throw "Missing or invalid checksum for $archive"
        }
        $expected = $Matches[1]
        if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $expected) {
            throw "SHA-256 mismatch for $archive"
        }

        Add-Type -AssemblyName System.IO.Compression.FileSystem
        $staged = Join-Path $work 'bomloom.exe'
        $package = [IO.Compression.ZipFile]::OpenRead($zip)
        try {
            $entry = $package.GetEntry('bomloom.exe')
            if (!$entry -or !$entry.Length) { throw 'Missing or empty binary.' }
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $staged)
        } finally {
            $package.Dispose()
        }
        $dest = Join-Path $dir 'bomloom.exe'
        if ([IO.File]::Exists($dest)) {
            [IO.File]::Replace($staged, $dest, (Join-Path $work 'previous.exe'))
        } else {
            [IO.File]::Move($staged, $dest)
        }
        Write-Host "Installed $dest"
        if (($env:Path -split ';') -notcontains $dir) {
            Write-Host "Add $dir to your PATH to run bomloom."
        }
    } finally {
        Remove-Item -LiteralPath $work -Recurse -Force
    }
}
