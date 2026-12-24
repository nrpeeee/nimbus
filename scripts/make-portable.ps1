# Builds Nimbus-<version>-portable-<arch>.zip from an already-built release:
#   pnpm tauri build --target x86_64-pc-windows-msvc --bundles nsis   (in apps/desktop)
#   pwsh scripts/make-portable.ps1 -Target x86_64-pc-windows-msvc
# Unzip anywhere and run Nimbus.exe. The `portable.txt` file in the zip makes the app keep its data in a
# `data` folder next to it. Needs the WebView2 runtime (included in Windows 11 and current Windows 10).
param(
  [string]$Target = 'x86_64-pc-windows-msvc',
  [string]$OutDir = 'dist-portable'
)

$ErrorActionPreference = 'Stop'
trap {
  Write-Host "ERROR: $_" -ForegroundColor Red
  if ([Environment]::UserInteractive -and -not [Console]::IsInputRedirected) {
    Read-Host 'Press Enter to close' | Out-Null
  }
  exit 1
}

$root = Split-Path $PSScriptRoot -Parent
$release = Join-Path $root "target/$Target/release"
# A plain `pnpm tauri build` (no --target) puts the build in target/release.
if (-not (Test-Path -LiteralPath (Join-Path $release 'nimbus-desktop.exe'))) {
  $plain = Join-Path $root 'target/release'
  if (Test-Path -LiteralPath (Join-Path $plain 'nimbus-desktop.exe')) { $release = $plain }
}

$exe = Join-Path $release 'nimbus-desktop.exe'
$dll = Join-Path $release 'libmpv-2.dll'
foreach ($f in @($exe, $dll)) { if (-not (Test-Path -LiteralPath $f)) { throw "Missing $f. Build the app for $Target first." } }
$version = (Get-Content -LiteralPath (Join-Path $root 'apps/desktop/src-tauri/tauri.conf.json') -Raw | ConvertFrom-Json).version
if ([string]::IsNullOrWhiteSpace($version)) { throw 'Missing version in tauri.conf.json.' }
$arch = if ($Target -like 'aarch64*') { 'arm64' } else { 'x64' }
$name = "Nimbus-$version-portable-$arch"
$outRoot = Join-Path $root $OutDir
$stage = Join-Path $outRoot $name
$zip = Join-Path $outRoot "$name.zip"
if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
New-Item -ItemType Directory -Force $stage | Out-Null
try {
  Copy-Item -LiteralPath $exe -Destination (Join-Path $stage 'Nimbus.exe')
  Copy-Item -LiteralPath $dll -Destination $stage
  Copy-Item -LiteralPath (Join-Path $root 'LICENSE') -Destination (Join-Path $stage 'LICENSE.txt')
  Copy-Item -LiteralPath (Join-Path $root 'THIRD_PARTY_NOTICES.md') -Destination $stage
  Set-Content -LiteralPath (Join-Path $stage 'portable.txt') "Delete this file to store Nimbus's data in your user profile instead of the data folder next to Nimbus.exe."
  if (Test-Path -LiteralPath $zip) { Remove-Item -LiteralPath $zip -Force }
  Get-ChildItem -LiteralPath $stage | Compress-Archive -DestinationPath $zip
} finally {
  if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force -ErrorAction SilentlyContinue }
}

Write-Output $zip