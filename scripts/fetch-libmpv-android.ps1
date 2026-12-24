# Download the libmpv Android library (mpv + FFmpeg + JNI wrapper) that the TV app plays video
# with, into apps\android-tv\app\libs, and check its SHA-256. It is
# jarnedemeulemeester/libmpv-android v1.0.0, from Maven Central, where published versions can't change.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
Set-Location (Join-Path $PSScriptRoot '..')
$url = 'https://repo1.maven.org/maven2/dev/jdtech/mpv/libmpv/1.0.0/libmpv-1.0.0.aar'
$sha256 = 'df146592480fc8418415a06b1f1a1d6318b0088e21f52254b0e9a82b61ca8fa2'
$dest = 'apps\android-tv\app\libs'
$aar = Join-Path $dest 'libmpv-release.aar'

if (Test-Path $aar) {
  $got = (Get-FileHash $aar -Algorithm SHA256).Hash.ToLowerInvariant()
  if ($got -ne $sha256) { throw "$aar has SHA-256 $got, expected $sha256 (delete it to download again)" }
  Write-Host "libmpv AAR already in $dest"
  return
}

[Net.ServicePointManager]::SecurityProtocol = ([Net.SecurityProtocolType]::Tls12 -bor [Net.SecurityProtocolType]::Tls13)
New-Item -ItemType Directory -Force $dest | Out-Null
try {
  Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile "$aar.part"
  $got = (Get-FileHash "$aar.part" -Algorithm SHA256).Hash.ToLowerInvariant()
  if ($got -ne $sha256) {
    throw "downloaded AAR has SHA-256 $got, expected $sha256"
  }
  
  Move-Item -Force "$aar.part" $aar
} finally {
  if (Test-Path "$aar.part") { Remove-Item -Force "$aar.part" -ErrorAction SilentlyContinue }
}