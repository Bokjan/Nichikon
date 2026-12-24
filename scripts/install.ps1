# Installs or updates the collector as a service on Windows. A part of every release, so that this
# always gets the latest one. In a terminal that was opened as an administrator:
#
#   & ([scriptblock]::Create((irm https://github.com/Bokjan/Nichikon/releases/latest/download/install.ps1))) --server-url 'https://example.com'
#
# It downloads the program, compares its checksum, and starts it with `install` and the given options.
# Everything else is done by the program, which also asks for the credential. Without options, it
# updates an installed collector.
#
# For PowerShell 5.1, which is part of Windows, and later. It ends with `throw`, because `exit` would
# close the window.

$ErrorActionPreference = 'Stop'
# Drawing the progress makes a download many times slower in 5.1.
$ProgressPreference = 'SilentlyContinue'

$releases = 'https://github.com/Bokjan/Nichikon/releases/latest/download'
# Only for tests.
if ($env:NICHIKON_RELEASE_URL) { $releases = $env:NICHIKON_RELEASE_URL }

$user = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if (-not $user.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'This needs the rights of an administrator. Open the terminal with "Run as administrator" and try again. Nothing was changed.'
}
if (-not [Environment]::Is64BitOperatingSystem) {
    throw 'The collector needs a 64-bit Windows. Nothing was changed.'
}

$archive = 'nichikon-collector-windows-x64.zip'
$dir = Join-Path ([IO.Path]::GetTempPath()) ('nichikon-' + [Guid]::NewGuid())
New-Item -ItemType Directory -Path $dir | Out-Null
try {
    Write-Host "Downloading $archive ..."
    foreach ($file in $archive, 'SHA256SUMS') {
        try {
            Invoke-WebRequest -UseBasicParsing -Uri "$releases/$file" -OutFile (Join-Path $dir $file)
        } catch {
            throw "Cannot download $releases/$file. Nothing was changed. $_"
        }
    }

    # Exactly one line has to be about this file.
    $expected = @(Get-Content (Join-Path $dir 'SHA256SUMS') |
        ForEach-Object { , ($_ -split '\s+\*?') } |
        Where-Object { $_[1] -eq $archive } |
        ForEach-Object { $_[0] })
    $actual = (Get-FileHash -Algorithm SHA256 (Join-Path $dir $archive)).Hash
    if ($expected.Count -ne 1 -or $actual -ne $expected[0]) {
        throw "The checksum of $archive is wrong. Nothing was changed. Try again later."
    }

    Expand-Archive -Path (Join-Path $dir $archive) -DestinationPath $dir
    & (Join-Path $dir 'nichikon-collector.exe') install @args
    if ($LASTEXITCODE -ne 0) { throw 'The collector says above what is wrong.' }
} finally {
    Remove-Item -Recurse -Force $dir -ErrorAction SilentlyContinue
}
