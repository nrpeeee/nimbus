# Test the real in-app update (Settings > Check for updates > Install) on one PC, with no GitHub.
#
#   1. .\scripts\test-updater.ps1 -Step old
#        Builds a normal-looking installer whose update address is http://127.0.0.1:8765/latest.json.
#        Install it (run the .exe from target\release\bundle\nsis).
#   2. .\scripts\test-updater.ps1 -Step new -KeyPath C:\path\to\your-updater.key
#        Builds the next version (default 0.3.1) signed with your updater key, copies it to dist-update-test\
#        and writes latest.json there. Needs the key's password in $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD
#        if it has one. The version in the repo is put back afterwards.
#   3. .\scripts\test-updater.ps1 -Step serve
#        Serves dist-update-test\ on 127.0.0.1:8765. Leave it running, open the installed app, go to
#        Settings > About > Check for updates, then Install.
#
# The updater only installs a build signed by the key that matches the public key in tauri.conf.json, so use the
# private key from the same pair. Never commit the key.
param(
  [Parameter(Mandatory = $true)][ValidateSet('old', 'new', 'serve')][string]$Step,
  [string]$KeyPath,
  [string]$NewVersion = '0.3.1',
  [int]$Port = 8765
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$desktop = Join-Path $root 'apps\desktop'
$out = Join-Path $root 'dist-update-test'
$testConf = Join-Path $desktop 'src-tauri\tauri.updater-test.conf.json'
$url = "http://127.0.0.1:$Port"

# JSON without a byte-order mark: Windows PowerShell's `-Encoding UTF8` adds one, which JSON parsers can reject.
function Write-Json($value, [string]$path) {
  [System.IO.File]::WriteAllText($path, ($value | ConvertTo-Json -Depth 6), (New-Object System.Text.UTF8Encoding $false))
}

function Write-TestConfig([bool]$artifacts) {
  $conf = [ordered]@{
    bundle  = @{ createUpdaterArtifacts = $artifacts }
    plugins = @{ updater = [ordered]@{ endpoints = @("$url/latest.json"); dangerousInsecureTransportProtocol = $true } }
  }
  Write-Json $conf $testConf
}

function Invoke-Build {
  Push-Location $desktop
  try {
    pnpm tauri build --bundles nsis --config src-tauri/tauri.updater-test.conf.json
    if ($LASTEXITCODE -ne 0) { throw 'tauri build failed' }
  } finally { Pop-Location }
}

try {
  switch ($Step) {
    'old' {
      Write-TestConfig $false
      Invoke-Build
      $exe = Get-ChildItem (Join-Path $root 'target\release\bundle\nsis') -Filter '*-setup.exe' | Sort-Object LastWriteTime | Select-Object -Last 1
      Write-Host "Install this one, then run -Step new: $($exe.FullName)"
    }
    'new' {
      if (-not $KeyPath -or -not (Test-Path $KeyPath)) { throw 'Pass -KeyPath to your updater private key (the one that matches the public key in tauri.conf.json).' }
      $original = (Get-Content (Join-Path $root 'version.json') -Raw | ConvertFrom-Json).version
      # The CLI reads the key itself from this variable (it does not take a path here).
      $env:TAURI_SIGNING_PRIVATE_KEY = (Get-Content (Resolve-Path $KeyPath).Path -Raw).Trim()
      Write-TestConfig $true
      node (Join-Path $PSScriptRoot 'version.mjs') set $NewVersion
      try { Invoke-Build }
      finally { node (Join-Path $PSScriptRoot 'version.mjs') set $original }
      $exe = Get-ChildItem (Join-Path $root 'target\release\bundle\nsis') -Filter "*$NewVersion*-setup.exe" | Sort-Object LastWriteTime | Select-Object -Last 1
      if (-not $exe) { throw "No $NewVersion installer found." }
      $sig = "$($exe.FullName).sig"
      if (-not (Test-Path $sig)) { throw "No signature next to the installer ($sig). The updater key was not applied." }
      New-Item -ItemType Directory -Force $out | Out-Null
      Copy-Item $exe.FullName $out -Force
      Copy-Item $sig $out -Force
      $manifest = [ordered]@{
        version   = $NewVersion
        notes     = 'Local update test.'
        pub_date  = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
        platforms = @{ 'windows-x86_64' = [ordered]@{ signature = (Get-Content $sig -Raw).Trim(); url = "$url/$($exe.Name)" } }
      }
      Write-Json $manifest (Join-Path $out 'latest.json')
      Write-Host "Ready in $out. Now run -Step serve."
    }
    'serve' {
      if (-not (Test-Path (Join-Path $out 'latest.json'))) { throw 'Run -Step new first.' }
      node (Join-Path $PSScriptRoot 'serve-update.mjs') $out $Port
    }
  }
} finally {
  if ($Step -ne 'serve' -and (Test-Path $testConf)) { Remove-Item $testConf -Force }
}
