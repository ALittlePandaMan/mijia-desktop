# Build and stage the benchmark L3 Native Sidecar executable locally,
# then stamp its live SHA-256 digest into plugin.json (binary stays gitignored).
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    cargo build --release --offline
    New-Item -ItemType Directory -Force -Path bin | Out-Null
    $dst = Join-Path $PSScriptRoot 'bin/mijia-sidecar-rgb-screen-windows-x64.exe'
    Copy-Item -Path (Join-Path $PSScriptRoot 'target/release/mijia-sidecar-rgb-screen.exe') -Destination $dst -Force
    $sha256 = (Get-FileHash -Path $dst -Algorithm SHA256).Hash.ToLowerInvariant()
    $manifestPath = Join-Path $PSScriptRoot 'plugin.json'
    $json = Get-Content -Path $manifestPath -Raw
    $updated = [regex]::Replace($json, '"sha256":\s*"[0-9a-fA-F]{64}"', "`"sha256`": `"$sha256`"")
    Set-Content -Path $manifestPath -Value $updated -NoNewline
    Write-Output "Staged $dst (SHA-256: $sha256)"
} finally {
    Pop-Location
}
