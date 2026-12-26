# The same as collector-service-test.sh, for Windows. Needs the rights of an administrator.
#
#   scripts\collector-service-test.ps1 <collector.exe> <simulator.exe>

param(
    [Parameter(Mandatory)] [string] $New,
    [Parameter(Mandatory)] [string] $Simulator
)
$ErrorActionPreference = 'Stop'
$New = (Resolve-Path $New).Path
$Simulator = (Resolve-Path $Simulator).Path
$installed = Join-Path $env:ProgramFiles 'Nichikon Collector\nichikon-collector.exe'
$private = Join-Path $env:ProgramFiles 'Nichikon Collector\private'
$settings = Join-Path $private 'settings'

if (Test-Path $installed) {
    throw 'There is a collector on this computer. This test would replace and remove it.'
}

# Gives the output, including errors, as one text. A program that writes an error is not one of
# PowerShell itself here.
function Invoke-Program([string] $Program, [string[]] $Arguments, [string] $InputText) {
    $ErrorActionPreference = 'Continue'
    $output = if ($InputText) { $InputText | & $Program @Arguments 2>&1 } else { & $Program @Arguments 2>&1 }
    $script:code = $LASTEXITCODE
    $text = ($output | ForEach-Object { "$_" }) -join "`n"
    Write-Host $text
    $text
}
# Runs install.ps1. Gives what it and the program say, and why it stopped, as one text as well.
function Invoke-Script([scriptblock] $Script) {
    $output = try { & $Script --log-level debug } catch { "$_" }
    $text = ($output | ForEach-Object { "$_" }) -join "`n"
    Write-Host $text
    $text
}
function Assert([bool] $Condition, [string] $What) {
    if (-not $Condition) { throw "FAILED: $What" }
}
function Assert-Rule {
    $rule = Get-NetFirewallRule -DisplayName 'NichikonCollector'
    Assert (@($rule).Count -eq 1) 'one firewall rule'
    Assert (($rule | Get-NetFirewallApplicationFilter).Program -eq $installed) 'program of the rule'
    Assert (($rule | Get-NetFirewallPortFilter).Protocol -eq 'UDP') 'protocol of the rule'
}
function Get-Unsent {
    $status = Invoke-Program $installed @('status')
    if ($status -match '(?m)^Not sent: *(\d+) readings') { [int] $Matches[1] } else { -1 }
}

$work = Join-Path ([IO.Path]::GetTempPath()) ('nichikon-test-' + [Guid]::NewGuid())
New-Item -ItemType Directory -Path $work | Out-Null
# With an input that stays open, since it takes commands from there.
$info = New-Object Diagnostics.ProcessStartInfo $Simulator, '--bind 127.0.0.1:13610'
$info.UseShellExecute = $false
$info.RedirectStandardInput = $true
$processes = @([Diagnostics.Process]::Start($info))
$isDone = $false
try {
    Write-Host '== Install. Nothing answers at the server, so it has to say that there is no connection.'
    $output = Invoke-Program $New @('install', '--token-stdin', '--server-url', 'http://127.0.0.1:9',
        '--device-ip', '127.0.0.1', '--device-port', '13610', '--local-port', '0') 'nkc_made-up'
    Assert ($code -eq 1 -and $output -match 'no connection so far. The service is installed') 'install'

    Write-Host '== It runs under its own account, and nobody else can read the credential.'
    $status = Invoke-Program $installed @('status')
    Assert ($status -match '(?m)^Service: *running') 'running'
    Assert ($status -match '(?m)^Connection: *not connected') 'not connected'
    Assert ($status -match 'using the device') 'device'
    Assert ($status -notmatch 'nkc_made-up') 'credential in the status'
    $service = Get-CimInstance Win32_Service -Filter "Name='NichikonCollector'"
    Assert ($service.StartName -eq 'NT SERVICE\NichikonCollector') "account $($service.StartName)"
    Assert ($service.StartMode -eq 'Auto') "start $($service.StartMode)"
    Assert ((Get-Content $settings) -contains '--token=nkc_made-up') 'stored credential'
    $who = (Get-Acl $settings).Access | ForEach-Object {
        try { $_.IdentityReference.Translate([Security.Principal.SecurityIdentifier]).Value }
        catch { "$($_.IdentityReference)" }
    } | Sort-Object -Unique
    Write-Host "Can read it: $who"
    $own = (New-Object Security.Principal.NTAccount 'NT SERVICE\NichikonCollector').Translate(
        [Security.Principal.SecurityIdentifier]).Value
    Assert (-not (Compare-Object $who @('S-1-5-18', 'S-1-5-32-544', $own))) 'rights of the credential'
    # It can write its data and its log, but not the settings.
    foreach ($place in 'settings', 'data', 'log') {
        $right = (Get-Acl (Join-Path $private $place)).Access |
            Where-Object { "$($_.IdentityReference)" -eq 'NT SERVICE\NichikonCollector' } |
            ForEach-Object { $_.FileSystemRights }
        $canWrite = ($right -band [Security.AccessControl.FileSystemRights]::WriteData) -ne 0
        Assert ($canWrite -eq ($place -ne 'settings')) "right to write: $place"
    }
    Assert (Select-String -Quiet 'using the device' (Join-Path $private 'log\collector.log')) 'log'
    Assert-Rule

    Write-Host '== Readings wait on the disk.'
    $seconds = 0
    while (($before = Get-Unsent) -lt 1) {
        Assert ($seconds -lt 150) 'readings'
        Start-Sleep 5
        $seconds += 5
    }

    Write-Host '== Update through the script, from a release on this computer. Settings and readings stay.'
    $release = Join-Path $work 'release'
    New-Item -ItemType Directory -Path $release | Out-Null
    Copy-Item $New (Join-Path $work 'nichikon-collector.exe')
    $archive = Join-Path $release 'nichikon-collector-windows-x64.zip'
    Compress-Archive (Join-Path $work 'nichikon-collector.exe') $archive
    Copy-Item (Join-Path $PSScriptRoot 'install.ps1') $release
    $sums = Join-Path $release 'SHA256SUMS'
    Set-Content -Encoding ascii $sums "$('0' * 64)  nichikon-collector-windows-x64.zip"
    $python = @('-m', 'http.server', '13680', '--bind', '127.0.0.1', '--directory', "`"$release`"")
    $processes += Start-Process python $python -PassThru -WindowStyle Hidden
    Start-Sleep 3
    $env:NICHIKON_RELEASE_URL = 'http://127.0.0.1:13680'
    $script = [scriptblock]::Create((Invoke-RestMethod "$env:NICHIKON_RELEASE_URL/install.ps1"))

    $message = Invoke-Script $script
    Assert ($message -match 'checksum') "a wrong checksum: $message"
    Assert ((Invoke-Program $installed @('status')) -match '(?m)^Service: *running') 'still running'

    # As after a long time, so that the update has to move the files of the log.
    Stop-Service NichikonCollector
    foreach ($name in 'collector', 'collector.1', 'collector.2', 'collector.3') {
        [IO.File]::WriteAllText((Join-Path $private "log\$name.log"), ("a line that fills it`n" * 47000).PadRight(999999))
    }
    $hash = (Get-FileHash $archive).Hash.ToLower()
    Set-Content -Encoding ascii $sums "$hash  nichikon-collector-windows-x64.zip"
    $message = Invoke-Script $script
    # There is still no server.
    Assert ($message -match 'The collector says above') "update: $message"
    Assert ((Get-Unsent) -ge $before) 'readings after the update'
    Assert ((Get-Content $settings) -contains '--log-level=DEBUG') 'option of the update'
    Assert ((Get-Content $settings) -contains '--token=nkc_made-up') 'credential after the update'
    $logs = @(Get-ChildItem (Join-Path $private 'log'))
    Assert ($logs.Count -eq 4) "files of the log: $($logs.Count)"
    Assert ((Get-Item (Join-Path $private 'log\collector.log')).Length -lt 900000) 'a new file for the log'
    Assert (-not (Test-Path ([IO.Path]::ChangeExtension($installed, 'old')))) 'the old program is gone'

    Write-Host '== An update that fails after the service was stopped. Everything goes on as before.'
    $log = Join-Path $private 'log\collector.log'
    $former = Get-Content -Raw $settings
    $hash = (Get-FileHash $installed).Hash
    $found = @(Select-String 'using the device' $log).Count
    # Another program, which works just as well.
    $other = Join-Path $work 'other.exe'
    Copy-Item $New $other
    $stream = [IO.File]::Open($other, 'Append')
    $stream.WriteByte(0)
    $stream.Close()
    # The new settings cannot be written, because a folder has the name of the temporary file.
    New-Item -ItemType Directory -Path "$settings.tmp" | Out-Null
    $output = Invoke-Program $other @('install', '--log-level', 'warn')
    Assert ($code -eq 1 -and $output -match 'the collector goes on as before') 'the failed update'
    Remove-Item "$settings.tmp"
    Assert ((Get-Content -Raw $settings) -eq $former) 'the former settings'
    Assert ((Get-FileHash $installed).Hash -eq $hash) 'the former program'
    Assert (-not (Test-Path ([IO.Path]::ChangeExtension($installed, 'old')))) 'no other program is left'
    Assert-Rule
    Assert ((Invoke-Program $installed @('status')) -match '(?m)^Service: *running') 'running again'
    $seconds = 0
    while (@(Select-String 'using the device' $log).Count -le $found) {
        Assert ($seconds -lt 60) 'the device after the failed update'
        Start-Sleep 2
        $seconds += 2
    }
    Assert ((Get-Unsent) -ge $before) 'readings after the failed update'

    Write-Host '== Remove it. The readings stay.'
    $output = Invoke-Program $installed @('uninstall')
    Assert ($code -eq 0 -and $output -match 'readings have not been sent yet') 'uninstall'
    Assert (-not (Test-Path $installed)) 'the program is gone'
    Assert (-not (Get-Service NichikonCollector -ErrorAction SilentlyContinue)) 'the service is gone'
    Assert (-not (Get-NetFirewallRule -DisplayName 'NichikonCollector' -ErrorAction SilentlyContinue)) 'the rule is gone'

    Write-Host '== Delete them as well. Nothing is left.'
    $null = Invoke-Program $New @('uninstall', '--delete-data')
    Assert ($code -eq 0) 'uninstall --delete-data'
    Assert (-not (Test-Path (Split-Path $installed))) 'the folder with everything is gone'
    Write-Host '== Everything works.'
    $isDone = $true
} finally {
    if (-not $isDone) {
        try {
            if (Test-Path $installed) { $null = Invoke-Program $installed @('status') }
            $null = Invoke-Program $New @('uninstall', '--delete-data')
        } catch { Write-Host "cannot clean up: $_" }
    }
    $processes | ForEach-Object { Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue }
    Remove-Item Env:NICHIKON_RELEASE_URL -ErrorAction SilentlyContinue
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
