# Launch the signed packages on an isolated Windows release runner.
param(
    [ValidateSet('windows-x64','windows-arm64')][string]$Platform = 'windows-x64',
    [string]$ArtifactDirectory = "artifacts/$Platform"
)

$ErrorActionPreference = 'Stop'

# Tauri's single-instance plugin owns a visible zero-size message window.
# Match the configured user window by title and process.
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;

public static class ClientWindow
{
    private delegate bool Callback(IntPtr window, IntPtr param);
    [DllImport("user32.dll")]
    private static extern bool EnumWindows(Callback callback, IntPtr param);
    [DllImport("user32.dll")]
    private static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")]
    private static extern uint GetWindowThreadProcessId(IntPtr window, out uint processId);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern int GetWindowText(IntPtr window, StringBuilder text, int length);

    public static bool IsVisible(uint processId, string caption)
    {
        bool found = false;
        EnumWindows((window, _) =>
        {
            GetWindowThreadProcessId(window, out uint owner);
            if (owner != processId || !IsWindowVisible(window)) return true;
            var title = new StringBuilder(512);
            GetWindowText(window, title, title.Capacity);
            found = title.ToString() == caption;
            return !found;
        }, IntPtr.Zero);
        return found;
    }
}
'@

function Start-Client($Executable, $DataDirectory, [string[]]$Arguments = @()) {
    $launch = [Diagnostics.ProcessStartInfo]::new($Executable)
    $launch.UseShellExecute = $false
    $launch.WorkingDirectory = Split-Path -Parent $Executable
    $launch.Environment['LOCALAPPDATA'] = $DataDirectory
    $launch.Environment['WEBVIEW2_USER_DATA_FOLDER'] = Join-Path $DataDirectory 'webview'
    foreach ($argument in $Arguments) { $launch.ArgumentList.Add($argument) }
    [Diagnostics.Process]::Start($launch)
}

function Wait-ForClientWindow($Process, [string]$Title) {
    for ($attempt = 0; $attempt -lt 160; $attempt++) {
        $Process.Refresh()
        if ($Process.HasExited) { throw "Client exited during launch ($($Process.ExitCode))." }
        if ([ClientWindow]::IsVisible($Process.Id, $Title)) { return }
        Start-Sleep -Milliseconds 250
    }
    throw 'Client window did not become visible.'
}

$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
if (![Security.Principal.WindowsPrincipal]::new($identity).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Run this SCM smoke test in an elevated shell on an isolated Windows runner.'
}
$telemetryService = 'MijiaDesktopTelemetry'
$telemetryPath = Join-Path $env:ProgramW6432 $telemetryService
if ((Get-Service -Name $telemetryService -ErrorAction SilentlyContinue) -or (Test-Path -LiteralPath $telemetryPath)) {
    throw 'The smoke runner must start without an existing Mijia telemetry service.'
}

function Assert-TelemetryRemoved {
    $until = [Diagnostics.Stopwatch]::StartNew()
    while ((Get-Service -Name $telemetryService -ErrorAction SilentlyContinue) -and $until.Elapsed.TotalSeconds -lt 10) {
        Start-Sleep -Milliseconds 200
    }
    if ((Get-Service -Name $telemetryService -ErrorAction SilentlyContinue) -or
        (Test-Path -LiteralPath $telemetryPath) -or
        (Get-Process -Name 'mijia-telemetry-service' -ErrorAction SilentlyContinue)) {
        throw 'NSIS uninstall left the telemetry service, process or protected directory.'
    }
}
function Read-TelemetryFrame {
    $pipe = [IO.Pipes.NamedPipeClientStream]::new('.', 'io.mijiadesktop.telemetry.v1', [IO.Pipes.PipeDirection]::In,
        [IO.Pipes.PipeOptions]::Asynchronous, [Security.Principal.TokenImpersonationLevel]::Identification)
    try {
        $pipe.Connect(2000)
        $reader = [IO.StreamReader]::new($pipe)
        $task = $reader.ReadLineAsync()
        if (!$task.Wait(2000) -or !$task.Result -or $task.Result.Length -gt 8192) {
            throw 'Telemetry pipe did not return a bounded snapshot.'
        }
        $frame = $task.Result | ConvertFrom-Json
        if ($frame.version -ne 1 -or $null -eq $frame.values) { throw 'Invalid telemetry handshake.' }
    } finally { $pipe.Dispose() }
}

$config = Get-Content -LiteralPath 'src-tauri/tauri.conf.json' -Raw | ConvertFrom-Json
$clientTitle = ($config.app.windows | Where-Object label -EQ 'main').title
if (!$clientTitle) { throw 'The main window title is missing.' }
$uninstallRegistry = Join-Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall' $config.productName
$telemetryRegistry = 'HKLM:\SOFTWARE\io.mijiadesktop.client\TelemetryInstall'
if ((Test-Path -LiteralPath $uninstallRegistry) -or (Test-Path -LiteralPath $telemetryRegistry)) {
    throw 'The smoke runner must start without an existing machine installation.'
}
$version = (Get-Content -LiteralPath 'package.json' -Raw | ConvertFrom-Json).version
$prefix = "mijia-desktop-v$version-$Platform"
$work = Join-Path $env:RUNNER_TEMP ('mijia-package-smoke-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null

$install = Join-Path $work 'installed'
$installer = (Resolve-Path -LiteralPath (Join-Path $ArtifactDirectory "$prefix-setup.exe")).Path
$setup = Start-Process -FilePath $installer -ArgumentList "/S /D=$install" -WindowStyle Hidden -PassThru
try {
    if (!$setup.WaitForExit(120000) -or $setup.ExitCode -ne 0) { throw 'Silent NSIS installation failed.' }
} finally {
    if (!$setup.HasExited) { $setup.Kill() }
}
$releaseInfo = Get-Content -LiteralPath (Join-Path $ArtifactDirectory 'build.json') -Raw | ConvertFrom-Json
$framework = Get-ItemPropertyValue -LiteralPath 'HKLM:\SOFTWARE\Microsoft\NET Framework Setup\NDP\v4\Full' -Name Release -ErrorAction SilentlyContinue
if ($Platform -eq 'windows-x64' -and $framework -ge 461808) {
    $telemetry = Get-CimInstance -ClassName Win32_Service -Filter "Name='$telemetryService'"
    if ($telemetry.State -ne 'Running' -or $telemetry.StartMode -ne 'Auto' -or
        $telemetry.PathName -ne ('"' + (Join-Path $telemetryPath 'mijia-telemetry-service.exe') + '"') -or
        (Get-ItemProperty -LiteralPath "HKLM:\SYSTEM\CurrentControlSet\Services\$telemetryService" -Name DelayedAutoStart -ErrorAction SilentlyContinue).DelayedAutoStart -eq 1) {
        throw 'Telemetry service is missing or has the wrong SCM configuration.'
    }
    Read-TelemetryFrame
    $telemetryManifest = Join-Path $telemetryPath 'manifest.json'
    if ((Get-FileHash -LiteralPath $telemetryManifest).Hash -ne $releaseInfo.telemetry.digest) {
        throw 'Installed telemetry manifest hash differs from the verified build.'
    }
    $installedTelemetry = Get-Content -LiteralPath $telemetryManifest -Raw | ConvertFrom-Json
    if ($installedTelemetry.framework -ne 'net472' -or
        (Get-ChildItem -LiteralPath $telemetryPath -File | Where-Object Name -Match '^(?:coreclr|hostfxr|hostpolicy|pawnio[-_])')) {
        throw 'The protected telemetry directory contains a runtime or a temporary installer.'
    }
    foreach ($member in $installedTelemetry.serviceFiles.PSObject.Properties) {
        if ($member.Name -notmatch '^[A-Za-z0-9_.-]+$' -or
            (Get-FileHash -LiteralPath (Join-Path $telemetryPath $member.Name)).Hash -ne $member.Value) {
            throw 'Installed telemetry service file hash mismatch.'
        }
    }
} else {
    Assert-TelemetryRemoved
    if (Test-Path -LiteralPath $telemetryRegistry) { throw 'Unexpected telemetry registration.' }
    Write-Host 'installed: no telemetry service.'
}
$installedBroker = Join-Path $install 'mijia-hardware-broker.exe'
if (!(Test-Path -LiteralPath $installedBroker -PathType Leaf)) { throw 'NSIS installation is missing its hardware broker.' }
$portable = Join-Path $work 'portable'
Expand-Archive -LiteralPath (Join-Path $ArtifactDirectory "$prefix-portable.zip") -DestinationPath $portable
if (Get-ChildItem -LiteralPath $portable -Recurse -File |
    Where-Object Name -Match '\.(?:zip|crate)$|^(?:mijia-telemetry-service|PawnIO_setup)') {
    throw 'Portable archive contains installer-only files or nested source archives.'
}
if ($releaseInfo.platform -ne $Platform) { throw 'Wrong build manifest architecture.' }
$expected = if ($Platform -eq 'windows-arm64') { 0xaa64 } else { 0x8664 }
foreach ($file in @('mijia-desktop.exe','mijia-hardware-broker.exe','media-decoder/mijia-media-decoder.exe')) {
    $installedFile = Join-Path $install $file
    $bytes = [IO.File]::ReadAllBytes($installedFile)
    $offset = [BitConverter]::ToInt32($bytes,60)
    $machine = [BitConverter]::ToUInt16($bytes,($offset+4))
    if ($machine -ne $expected) { throw "Incorrect PE machine $machine for $file" }
    $portableFile = Join-Path $portable $file
    if ($file -eq 'mijia-desktop.exe') {
        node --input-type=module -e "import fs from 'node:fs'; import {verifyInstalledExecutable} from './scripts/distribution-files.mjs'; verifyInstalledExecutable(...process.argv.slice(1).map(f=>fs.readFileSync(f)))" $installedFile $portableFile
        if ($LASTEXITCODE -ne 0) { throw 'Client differs between NSIS and portable distributions.' }
    } elseif ((Get-FileHash -LiteralPath $installedFile).Hash -ne (Get-FileHash -LiteralPath $portableFile).Hash) {
        throw "Payload mismatch for $file"
    }
}
if (!(Test-Path -LiteralPath (Join-Path $portable '.mijia-desktop-portable'))) {
    throw 'Portable archive is missing its launch marker.'
}

foreach ($variant in @(@{ Name = 'installed'; Path = $install })) {
    $executable = (Resolve-Path -LiteralPath (Join-Path $variant.Path 'mijia-desktop.exe')).Path
    $dataDirectory = Join-Path $work ($variant.Name + '-profile')
    $settings = Join-Path $dataDirectory 'io.mijiadesktop.client'
    New-Item -ItemType Directory -Path $settings -Force | Out-Null
    '{"autoCheckUpdates":false,"silentAutostart":true}' |
        Set-Content -LiteralPath (Join-Path $settings 'desktop-options-v1.json') -Encoding utf8NoBOM

    $client = Start-Client $executable $dataDirectory
    try {
        Wait-ForClientWindow $client $clientTitle
        Write-Host "$($variant.Name): window visible."
    } finally {
        if (!$client.HasExited) { $client.Kill(); $client.WaitForExit() }
    }

    if ($variant.Name -eq 'installed') {
        $client = Start-Client $executable $dataDirectory @('--autostart')
        try {
            for ($attempt = 0; $attempt -lt 24; $attempt++) {
                $client.Refresh()
                if ($client.HasExited) { throw "Silent startup exited ($($client.ExitCode))." }
                if ([ClientWindow]::IsVisible($client.Id, $clientTitle)) {
                    throw 'Silent startup showed the main window.'
                }
                Start-Sleep -Milliseconds 250
            }
            $activation = Start-Client $executable $dataDirectory
            try {
                Wait-ForClientWindow $client $clientTitle
                if (!$activation.WaitForExit(10000) -or $activation.ExitCode -ne 0) {
                    throw 'Manual launch did not reuse the running client.'
                }
            } finally {
                if (!$activation.HasExited) { $activation.Kill() }
            }
            Write-Host 'installed: silent startup and manual restoration passed.'
        } finally {
            if (!$client.HasExited) { $client.Kill(); $client.WaitForExit() }
        }
    }
}

# Run only against the test installation created above.
$expectedRoot = (Resolve-Path -LiteralPath $work).Path
$resolvedInstall = (Resolve-Path -LiteralPath $install).Path
if ([IO.Path]::GetDirectoryName($resolvedInstall) -ne $expectedRoot -or
    [IO.Path]::GetFileName($resolvedInstall) -ne 'installed') {
    throw 'Unexpected NSIS test installation path.'
}
$uninstaller = Join-Path $resolvedInstall 'uninstall.exe'
if (!(Test-Path -LiteralPath $uninstaller -PathType Leaf)) {
    throw 'NSIS installation is missing its uninstaller.'
}
$uninstallCopy = Join-Path $work 'uninstall-smoke.exe'
Copy-Item -LiteralPath $uninstaller -Destination $uninstallCopy
$process = Start-Process -FilePath $uninstallCopy -ArgumentList "/S _?=$resolvedInstall" -WindowStyle Hidden -PassThru
try {
    if (!$process.WaitForExit(120000) -or $process.ExitCode -ne 0) {
        throw 'Silent NSIS removal failed.'
    }
} finally {
    if (!$process.HasExited) { $process.Kill() }
}
$process.Dispose()
# The NSIS image can remain mapped briefly after the process exits.
# Retry only deletion of the isolated copy, never installation or uninstallation.
$cleanupTimer = [Diagnostics.Stopwatch]::StartNew()
while (Test-Path -LiteralPath $uninstallCopy -PathType Leaf) {
    try {
        Remove-Item -LiteralPath $uninstallCopy -ErrorAction Stop
        break
    } catch [System.IO.IOException], [System.UnauthorizedAccessException] {
        if ($cleanupTimer.Elapsed.TotalSeconds -ge 15) { throw }
        Start-Sleep -Milliseconds 250
    }
}
foreach ($name in @('mijia-desktop.exe', 'mijia-hardware-broker.exe')) {
    if (Test-Path -LiteralPath (Join-Path $resolvedInstall $name)) {
        throw "NSIS removal left $name."
    }
}
Write-Host 'installed: application and hardware broker removed.'

Assert-TelemetryRemoved
if ((Test-Path -LiteralPath $uninstallRegistry) -or (Test-Path -LiteralPath $telemetryRegistry)) {
    throw 'NSIS removal left the application or telemetry registration.'
}
if (Test-Path -LiteralPath $resolvedInstall) {
    $leftovers = Get-ChildItem -LiteralPath $resolvedInstall -Recurse -File -Filter '*.exe'
    if ($leftovers) { throw 'The isolated installation still contains executables.' }
}

$portableExe = Join-Path $portable 'mijia-desktop.exe'
$portableClient = Start-Client $portableExe (Join-Path $work 'portable-without-service-profile')
try {
    Wait-ForClientWindow $portableClient $clientTitle
    Assert-TelemetryRemoved
    Write-Host 'portable: window visible with no telemetry service.'
} finally {
    if (!$portableClient.HasExited) { $portableClient.Kill(); $portableClient.WaitForExit() }
}
