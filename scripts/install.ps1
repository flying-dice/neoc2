# Install neoc for Windows x64. Nothing is added to PATH automatically.
# irm https://raw.githubusercontent.com/flying-dice/neoc2/main/scripts/install.ps1 | iex
& {
    $ErrorActionPreference = 'Stop'
    $repo = 'flying-dice/neoc2'
    $asset = 'neoc-x86_64-pc-windows-msvc.exe'
    $arch = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
    if ($env:OS -ne 'Windows_NT' -or $arch -ne 'AMD64') {
        throw 'This installer requires Windows x64. For Linux or macOS use install.sh.'
    }

    $version = $env:NEOC_VERSION
    if (!$version -or $version -eq 'latest') {
        if ($env:NEOC_RELEASE_DIR) { throw 'Set NEOC_VERSION for local release assets.' }
        $version = (Invoke-RestMethod "https://api.github.com/repos/$repo/releases/latest").tag_name
    }
    if ($version -cnotmatch '^v?([0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?)$') {
        throw 'Expected a release version such as v0.0.2.'
    }
    $number = $Matches[1]
    $base = "https://github.com/$repo/releases/download/v$number"
    $dir = $env:NEOC_INSTALL_DIR
    if (!$dir) { $dir = Join-Path $env:USERPROFILE '.neoc\bin' }
    $dir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($dir)
    $dir = [IO.Directory]::CreateDirectory($dir).FullName
    $dest = Join-Path $dir 'neoc.exe'
    $stage = Join-Path $dir ([IO.Path]::GetRandomFileName())
    [void][IO.Directory]::CreateDirectory($stage)
    try {
        foreach ($name in 'SHA256SUMS', $asset) {
            $file = Join-Path $stage $name
            if ($env:NEOC_RELEASE_DIR) {
                Copy-Item -LiteralPath (Join-Path $env:NEOC_RELEASE_DIR $name) -Destination $file
            } else {
                Invoke-WebRequest -Uri "$base/$name" -OutFile $file -UseBasicParsing
            }
        }
        $pattern = '^([0-9a-fA-F]{64})\s+\*?' + [regex]::Escape($asset) + '$'
        $hashes = @(foreach ($line in Get-Content -LiteralPath (Join-Path $stage 'SHA256SUMS')) {
            if ($line -cmatch $pattern) { $Matches[1] }
        })
        $exe = Join-Path $stage $asset
        if ($hashes.Count -ne 1 -or (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash -ne $hashes[0]) {
            throw "Checksum mismatch for $asset"
        }
        $reported = & $exe --version
        if ($LASTEXITCODE -ne 0 -or "$reported" -cne "neoc $number") { throw "Unexpected version of $asset" }
        if ([IO.File]::Exists($dest)) {
            [IO.File]::Replace($exe, $dest, (Join-Path $stage 'previous.exe'))
        } else {
            [IO.File]::Move($exe, $dest)
        }
        Write-Host "Installed neoc $number at $dest"
        if ($env:NEOC_NO_PATH -ne '1' -and ($env:PATH -split ';') -notcontains $dir) {
            Write-Host "Add $dir to your user PATH to run neoc by name."
        }
    } finally {
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
}
