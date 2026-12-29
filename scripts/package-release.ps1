# Build a ready-to-ship Windows release zip under dist/.
# Requires: Rust toolchain, rust/bin/{HandBrakeCLI,ffmpeg,ffprobe}.exe.
param(
    [switch]$SkipBuild
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Set-Location $root

$cargoToml = Get-Content (Join-Path $root 'rust\Cargo.toml') -Raw
$m = [regex]::Match($cargoToml, '(?m)^version\s*=\s*"([^"]+)"')
if (-not $m.Success) { throw 'Could not read version from rust/Cargo.toml' }
$version = $m.Groups[1].Value

if (-not $SkipBuild) {
    Push-Location (Join-Path $root 'rust')
    try { & cargo build --release; if ($LASTEXITCODE -ne 0) { throw "cargo build failed ($LASTEXITCODE)" } }
    finally { Pop-Location }
}

$exe = Join-Path $root 'rust\target\release\hbbatchbeast.exe'
if (-not (Test-Path $exe)) { throw "Missing build output: $exe" }

$bins = @('HandBrakeCLI.exe', 'ffmpeg.exe', 'ffprobe.exe') | ForEach-Object { Join-Path $root "rust\bin\$_" }
foreach ($b in $bins) { if (-not (Test-Path $b)) { throw "Missing helper binary: $b" } }

foreach ($f in @('LICENSE', 'THIRD-PARTY-LICENSES.md', 'README.md', 'AI_GUIDE.md')) {
    if (-not (Test-Path (Join-Path $root $f))) { throw "Missing file: $f" }
}
if (-not (Test-Path (Join-Path $root 'licenses'))) { throw 'Missing licenses directory' }

$name = "HBBatchBeast-$version-win-x64"
$dist = Join-Path $root 'dist'
$stage = Join-Path $dist $name
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory -Force -Path $stage | Out-Null

Copy-Item $exe $stage
foreach ($b in $bins) { Copy-Item $b $stage }
Copy-Item (Join-Path $root 'LICENSE') $stage
Copy-Item (Join-Path $root 'THIRD-PARTY-LICENSES.md') $stage
Copy-Item (Join-Path $root 'README.md') $stage
Copy-Item (Join-Path $root 'AI_GUIDE.md') $stage
Copy-Item (Join-Path $root 'licenses') (Join-Path $stage 'licenses') -Recurse

$zip = Join-Path $dist "$name.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip

Write-Output "Release zip: $zip"
Get-ChildItem $stage | Select-Object Name, Length | Format-Table -AutoSize
