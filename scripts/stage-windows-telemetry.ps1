param ([string]$DotNet = 'dotnet')
$ErrorActionPreference = 'Stop'
$project = Join-Path $PSScriptRoot '..\src-tauri\telemetry-service\Mijia.Telemetry.csproj'
$stage = Join-Path $PSScriptRoot '..\src-tauri\telemetry-payload'
$work = Join-Path ([IO.Path]::GetTempPath()) ("mijia-telemetry-build-" + [Guid]::NewGuid())
$publish = Join-Path $work 'service'
$bootstrap = Get-Content -LiteralPath (Join-Path $PSScriptRoot '..\src-tauri\telemetry-service\PawnIo.cs') -Raw
$pawnHash = [regex]::Match($bootstrap, 'Sha256 = "([0-9a-f]{64})";').Groups[1].Value
$pawnUrl = [regex]::Match($bootstrap, 'DownloadUrl = "(https://[^"]+)";').Groups[1].Value
if (!$pawnHash -or !$pawnUrl) { throw 'The runtime PawnIO version and digest must be pinned.' }
New-Item -ItemType Directory -Path $work | Out-Null
try {
    & $DotNet publish $project -c Release -o $publish -p:RestoreLockedMode=true -p:DebugType=None
    if ($LASTEXITCODE -ne 0) { throw 'Telemetry service publish failed.' }
    $exe = Join-Path $publish 'mijia-telemetry-service.exe'
    & $exe --self-test
    if ($LASTEXITCODE -ne 0) { throw 'Telemetry service offline self-test failed.' }

    $files = [ordered]@{}
    $copy = [Collections.Generic.List[string]]::new()
    $remove = [Collections.Generic.List[string]]::new()
    $copy.Add('!macro CopyTelemetryPayload')
    $remove.Add('!macro RemoveTelemetryPayload')
    foreach ($file in (Get-ChildItem -LiteralPath $publish -File | Sort-Object Name)) {
        if ($file.Name -notmatch '^[a-zA-Z0-9][a-zA-Z0-9._-]{0,127}$') { throw 'Unexpected telemetry payload name.' }
        if ($file.Name -notmatch '\.(?:dll|exe\.config)$' -and $file.Name -ne 'mijia-telemetry-service.exe') {
            throw "Unexpected telemetry build output: $($file.Name)"
        }
        if ($file.Name -match '^(?:System\.Private\.|System\.Text\.Json|System\.Management|Microsoft\.Bcl\.|PawnIO_setup|coreclr|hostfxr|hostpolicy)') {
            throw "Unexpected bundled runtime or installer: $($file.Name)"
        }
        $files[$file.Name] = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
        $copy.Add('  File "${TELEMETRY_PAYLOAD_DIR}\service\' + $file.Name + '"')
        $remove.Add('  Delete "${TELEMETRY_PATH}\' + $file.Name + '"')
    }
    if (Get-ChildItem -LiteralPath $publish -Directory) { throw 'Unexpected nested telemetry payload.' }
    $copy.Add('  File "${TELEMETRY_PAYLOAD_DIR}\manifest.json"')
    $copy.Add('!macroend')
    $remove.Add('  Delete "${TELEMETRY_PATH}\PawnIO_setup.exe"')
    $remove.Add('  Delete "${TELEMETRY_PATH}\manifest.json"')
    $remove.Add('!macroend')
    $legacy = [Collections.Generic.List[string]]::new()
    $legacy.Add('!macro RemoveLegacyTelemetryPayload')
    foreach ($name in (Get-Content -LiteralPath (Join-Path $PSScriptRoot '..\src-tauri\windows\telemetry-v1-files.txt'))) {
        if ($name -notmatch '^[a-zA-Z0-9][a-zA-Z0-9._-]{0,127}$') { throw 'Unexpected legacy telemetry payload name.' }
        if (!$files.Contains($name)) { $legacy.Add('  Delete "${TELEMETRY_PATH}\' + $name + '"') }
    }
    $legacy.Add('!macroend')

    $stage = [IO.Path]::GetFullPath($stage)
    if ((Split-Path -Leaf $stage) -ne 'telemetry-payload' -or (Split-Path -Leaf (Split-Path -Parent $stage)) -ne 'src-tauri') {
        throw 'Unexpected telemetry staging path.'
    }
    if (Test-Path -LiteralPath $stage) {
        if ((Get-Item -LiteralPath $stage).Attributes -band [IO.FileAttributes]::ReparsePoint -or
            (Resolve-Path -LiteralPath $stage).Path -ne $stage) { throw 'Unsafe telemetry staging path.' }
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
    New-Item -ItemType Directory -Path $stage | Out-Null
    Copy-Item -LiteralPath $publish -Destination (Join-Path $stage 'service') -Recurse
    $manifest = [ordered]@{ format = 2; framework = 'net472'; pawnIoUrl = $pawnUrl; pawnIoSha256 = $pawnHash; serviceFiles = $files }
    $manifest | ConvertTo-Json -Depth 4 -Compress |
        Set-Content -LiteralPath (Join-Path $stage 'manifest.json') -Encoding utf8NoBOM
    $copy + $remove + $legacy | Set-Content -LiteralPath (Join-Path $stage 'payload-files.nsh') -Encoding utf8NoBOM
} finally {
    $workPath = [IO.Path]::GetFullPath($work)
    if ((Split-Path -Leaf $workPath) -like 'mijia-telemetry-build-*' -and
        (Split-Path -Parent $workPath).TrimEnd('\') -eq ([IO.Path]::GetTempPath()).TrimEnd('\') -and
        (Test-Path -LiteralPath $workPath)) {
        Remove-Item -LiteralPath $workPath -Recurse -Force
    }
}
