# Builds the release ZIP and standalone DLL into dist\.
# Run from the repository root: powershell -File tools\package.ps1
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$versionMatch = [regex]::Match((Get-Content -Raw Cargo.toml), '(?m)^version\s*=\s*"([^"]+)"')
if (-not $versionMatch.Success) { throw 'Could not read the package version from Cargo.toml' }
$version = $versionMatch.Groups[1].Value
$target = 'i686-pc-windows-msvc'
cargo build --locked --release --target $target
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }

$dll = Join-Path $root "target\$target\release\build_anywhere.dll"
if (-not (Test-Path -LiteralPath $dll -PathType Leaf)) { throw "Build output not found: $dll" }
$dist = Join-Path $root 'dist'
New-Item -ItemType Directory -Force -Path $dist | Out-Null
$zipPath = Join-Path $dist "patrician-build_anywhere-$version.zip"
$standaloneDll = Join-Path $dist 'build_anywhere.dll'
if (Test-Path -LiteralPath $zipPath) { Remove-Item -LiteralPath $zipPath }
Copy-Item -LiteralPath $dll -Destination $standaloneDll -Force

Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [System.IO.Compression.ZipFile]::Open($zipPath, 'Create')
try {
    $entries = @{
        'mods/build_anywhere.dll' = $dll
        'LICENSE' = Join-Path $root 'LICENSE'
        'README.md' = Join-Path $root 'README.md'
    }
    foreach ($name in ($entries.Keys | Sort-Object)) {
        [void][System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $entries[$name], $name, 'Optimal')
    }
} finally {
    $zip.Dispose()
}

Get-ChildItem -LiteralPath $dist -File | Select-Object Name, Length