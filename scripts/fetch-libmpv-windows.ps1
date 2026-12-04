# Download the pinned Windows libmpv, check its SHA-256, and put libmpv-2.dll in
# apps\desktop\src-tauri\libmpv\<arch>\. The archives are shinchiro/mpv-winbuild-cmake builds,
# mirrored in this repository's deps-libmpv release because shinchiro deletes old releases.
# To move to a newer build: upload its two mpv-dev-*.7z files to deps-libmpv, then change
# $Build and the hashes here (and THIRD_PARTY_NOTICES.md).
#   scripts\fetch-libmpv-windows.ps1 [-Arch x86_64|aarch64]
param([ValidateSet('x86_64', 'aarch64')][string]$Arch = 'x86_64')
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$Build = '20261105-git-3138fc8eea'   # mpv v0.42.0-1
$Sha256 = @{
  x86_64  = 'f463cc69a7a1610937688b837be9f005cf163c26f2e35e50aec8cc7bde2894b4'
  aarch64 = 'ebfd0e1f571f87e6a577da95ed6a58d90cc3ad2fe17c9af34ffcc4f75343bdd9'
}

[Net.ServicePointManager]::SecurityProtocol = ([Net.SecurityProtocolType]::Tls12 -bor [Net.SecurityProtocolType]::Tls13)
$root = Split-Path -Parent $PSScriptRoot
$name = "mpv-dev-$Arch-$Build.7z"
$archive = Join-Path ([IO.Path]::GetTempPath()) "$name.$([Guid]::NewGuid().ToString('N')).part"

try {
  Invoke-WebRequest -UseBasicParsing -Uri "https://github.com/nrpeeee/nimbus/releases/download/deps-libmpv/$name" -OutFile $archive
  $got = (Get-FileHash $archive -Algorithm SHA256).Hash.ToLowerInvariant()
  if ($got -ne $Sha256[$Arch]) {
    throw "$name has SHA-256 $got, expected $($Sha256[$Arch])"
  }

  $sevenZip = (Get-Command 7z -ErrorAction SilentlyContinue).Source
  if (-not $sevenZip) { $sevenZip = Join-Path $env:ProgramFiles '7-Zip\7z.exe' }
  if (-not (Test-Path $sevenZip)) { throw '7-Zip is needed to extract the archive (winget install 7zip.7zip).' }

  $dest = Join-Path $root "apps\desktop\src-tauri\libmpv\$Arch"
  New-Item -ItemType Directory -Force $dest | Out-Null
  & $sevenZip e $archive libmpv-2.dll "-o$dest" -y | Out-Null
  if ($LASTEXITCODE) { throw "7-Zip failed with exit code $LASTEXITCODE" }
  if (-not (Test-Path (Join-Path $dest 'libmpv-2.dll'))) {
    throw "libmpv-2.dll was not found inside $name"
  }
} finally {
  if (Test-Path $archive) { Remove-Item -Force $archive -ErrorAction SilentlyContinue }
}
Write-Host "libmpv-2.dll ($Arch, $Build) -> $dest"