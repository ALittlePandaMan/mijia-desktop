# Launch the signed packages on an isolated Windows release runner.
param([string]$ArtifactDirectory = 'artifacts/windows-x64')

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

$config = Get-Content -LiteralPath 'src-tauri/tauri.conf.json' -Raw | ConvertFrom-Json
$clientTitle = ($config.app.windows | Where-Object label -EQ 'main').title
if (!$clientTitle) { throw 'The main window title is missing.' }
$version = (Get-Content -LiteralPath 'package.json' -Raw | ConvertFrom-Json).version
$prefix = "mijia-desktop-v$version-windows-x64"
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
$installedBroker = Join-Path $install 'mijia-hardware-broker.exe'
if (!(Test-Path -LiteralPath $installedBroker -PathType Leaf)) { throw 'NSIS installation is missing its hardware broker.' }
$portable = Join-Path $work 'portable'
Expand-Archive -LiteralPath (Join-Path $ArtifactDirectory "$prefix-portable.zip") -DestinationPath $portable
$portableBroker = Join-Path $portable 'mijia-hardware-broker.exe'
if ((Get-FileHash -LiteralPath $installedBroker).Hash -ne (Get-FileHash -LiteralPath $portableBroker).Hash) {
    throw 'Broker differs between NSIS and portable distributions.'
}
if (!(Test-Path -LiteralPath (Join-Path $portable '.mijia-desktop-portable'))) {
    throw 'Portable archive is missing its launch marker.'
}

foreach ($variant in @(@{ Name = 'installed'; Path = $install }, @{ Name = 'portable'; Path = $portable })) {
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
$process = Start-Process -FilePath $uninstaller -ArgumentList "/S _?=$resolvedInstall" -WindowStyle Hidden -PassThru
try {
    if (!$process.WaitForExit(120000) -or $process.ExitCode -ne 0) {
        throw 'Silent NSIS removal failed.'
    }
} finally {
    if (!$process.HasExited) { $process.Kill() }
}
foreach ($name in @('mijia-desktop.exe', 'mijia-hardware-broker.exe')) {
    if (Test-Path -LiteralPath (Join-Path $resolvedInstall $name)) {
        throw "NSIS removal left $name."
    }
}
Write-Host 'installed: application and hardware broker removed.'
