# Installs spuk for the current user, without administrator rights:
#
#   irm https://dtnprt.github.io/spuk/install.ps1 | iex
#
# It downloads spuk.exe of the newest release from GitHub, checks the archive
# against the published SHA-256 sum, puts the program into
# %LOCALAPPDATA%\Programs\spuk and adds that directory to the user's PATH.
#
#   $env:SPUK_VERSION = '0.1.0-pre.17'    install this version instead of the newest
#   $env:SPUK_INSTALL_DIR = 'C:\tools'    install into this directory

# Everything is inside one block: a download cut short runs nothing, and the
# settings made here do not stay in the calling shell. There is no "exit",
# which would close that shell.
& {
    $ErrorActionPreference = 'Stop'
    # The progress bar makes downloads in Windows PowerShell very slow.
    $ProgressPreference = 'SilentlyContinue'
    $repo = 'dtnprt/spuk'

    if ($env:OS -ne 'Windows_NT') {
        throw 'spuk install: this script is for Windows only'
    }
    $arch = $env:PROCESSOR_ARCHITEW6432
    if (-not $arch) { $arch = $env:PROCESSOR_ARCHITECTURE }
    # Windows on ARM runs the x86_64 program in its emulation.
    if ($arch -ne 'AMD64' -and $arch -ne 'ARM64') {
        throw "spuk install: there is no binary for $arch"
    }
    # Older Windows PowerShell does not offer TLS 1.2 by itself.
    [Net.ServicePointManager]::SecurityProtocol =
        [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    $dir = $env:SPUK_INSTALL_DIR
    if (-not $dir) { $dir = Join-Path $env:LOCALAPPDATA 'Programs\spuk' }
    $dir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($dir)

    $version = $env:SPUK_VERSION
    if (-not $version) {
        # All releases so far are pre-releases, which "latest" leaves out, and
        # the list is not ordered by version.
        $releases = Invoke-RestMethod -Uri "https://api.github.com/repos/$repo/releases?per_page=100"
        $version = $releases |
            ForEach-Object { $_.tag_name -replace '^v' } |
            Where-Object { $_ -match '^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$' } |
            Sort-Object -Property `
                { [version]($_ -replace '-.*') },
                { [int]($_ -notmatch '-') },
                { [regex]::Replace($_, '\d+', { param($m) $m.Value.PadLeft(9, '0') }) } |
            Select-Object -Last 1
        if (-not $version) { throw 'spuk install: no release found' }
    }
    $version = $version -replace '^v'
    if ($version -notmatch '^[0-9A-Za-z.-]+$') {
        throw "spuk install: strange version: $version"
    }

    $name = "spuk-$version-x86_64-windows"
    $from = "https://github.com/$repo/releases/download/v$version"
    $work = Join-Path ([IO.Path]::GetTempPath()) ('spuk-install-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $work | Out-Null
    try {
        Write-Host "Downloading spuk $version ..."
        $zip = Join-Path $work "$name.zip"
        Invoke-WebRequest -UseBasicParsing -Uri "$from/$name.zip" -OutFile $zip
        Invoke-WebRequest -UseBasicParsing -Uri "$from/$name.zip.sha256" -OutFile "$zip.sha256"
        $expected = (-split (Get-Content -Raw -LiteralPath "$zip.sha256"))[0]
        if ((Get-FileHash -Algorithm SHA256 -LiteralPath $zip).Hash -ne $expected) {
            throw 'spuk install: the checksum does not match, nothing installed'
        }
        Expand-Archive -LiteralPath $zip -DestinationPath $work

        New-Item -ItemType Directory -Force -Path $dir | Out-Null
        $exe = Join-Path $dir 'spuk.exe'
        $new = Join-Path $dir 'spuk.exe.new'
        Copy-Item -Force -LiteralPath (Join-Path (Join-Path $work $name) 'spuk.exe') -Destination $new
        # Running sessions keep the program open. Windows does not let it be
        # overwritten then, but it can be renamed.
        if (Test-Path -LiteralPath $exe) {
            $old = 'spuk.exe.old-' + [guid]::NewGuid().ToString('N')
            Rename-Item -LiteralPath $exe -NewName $old
        }
        Rename-Item -LiteralPath $new -NewName 'spuk.exe'
        # Old programs go as soon as no session uses them any more.
        Get-ChildItem -LiteralPath $dir -Filter 'spuk.exe.old-*' |
            ForEach-Object { try { Remove-Item -Force -LiteralPath $_.FullName } catch { } }
        Write-Host "Installed $exe"
    }
    finally {
        Remove-Item -Recurse -Force -LiteralPath $work -ErrorAction SilentlyContinue
    }

    # The user's PATH is read and written in the registry as it stands, so that
    # entries such as %USERPROFILE%\bin are not replaced by their value.
    $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
    try {
        $path = [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
        $entries = @($path -split ';' | Where-Object { $_ })
        $known = $entries | Where-Object {
            [Environment]::ExpandEnvironmentVariables($_).TrimEnd('\') -eq $dir.TrimEnd('\')
        }
        if (-not $known) {
            $key.SetValue('Path', (($entries + $dir) -join ';'), 'ExpandString')
            # Setting and removing any variable tells Windows that the
            # environment has changed.
            $dummy = 'spuk-' + [guid]::NewGuid().ToString('N')
            [Environment]::SetEnvironmentVariable($dummy, '1', 'User')
            [Environment]::SetEnvironmentVariable($dummy, $null, 'User')
            Write-Host "Added $dir to your PATH"
        }
    }
    finally {
        $key.Close()
    }
    if (@($env:Path -split ';') -notcontains $dir) {
        $env:Path = "$env:Path;$dir"
    }
    $found = Get-Command spuk -CommandType Application -ErrorAction SilentlyContinue |
        Select-Object -First 1
    if ($found -and $found.Source -ne (Join-Path $dir 'spuk.exe')) {
        Write-Host "Note: another spuk comes first in your PATH: $($found.Source)"
    }
}
