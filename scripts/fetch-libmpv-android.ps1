# Download the libmpv Android library (mpv + FFmpeg + JNI wrapper) that the TV
# app plays video with, into apps\android-tv\app\libs. Needs the GitHub CLI (gh).
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
$dest = 'apps\android-tv\app\libs'
if (Get-ChildItem $dest -Filter *.aar -ErrorAction SilentlyContinue) { Write-Host "libmpv AAR already in $dest"; return }
New-Item -ItemType Directory -Force $dest | Out-Null
gh release download v1.0.0 --repo jarnedemeulemeester/libmpv-android --pattern '*.aar' --dir $dest
if ($LASTEXITCODE) { throw 'Could not download the libmpv AAR. Install the GitHub CLI (winget install GitHub.cli) and run gh auth login, or download the .aar from the release page into apps\android-tv\app\libs.' }
