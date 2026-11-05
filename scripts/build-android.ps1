# Build the Rust core for Android, refresh the Kotlin bindings and assemble the APK.
# Needs: ANDROID_HOME (SDK), ANDROID_NDK_HOME (NDK r28), cargo-ndk, JDK 17+.
#   powershell -ExecutionPolicy Bypass -File scripts\build-android.ps1
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')

node (Join-Path $PSScriptRoot 'version.mjs') bump
& (Join-Path $PSScriptRoot 'fetch-libmpv-android.ps1')

if (-not $env:ANDROID_HOME) { $env:ANDROID_HOME = Join-Path $env:LOCALAPPDATA 'Android\Sdk' }
if (-not $env:ANDROID_NDK_HOME) {
    $ndk = Get-ChildItem (Join-Path $env:ANDROID_HOME 'ndk') -Directory -ErrorAction SilentlyContinue | Sort-Object Name | Select-Object -Last 1
    if (-not $ndk) { throw 'No NDK found. Install "NDK (Side by side)" in Android Studio > SDK Manager > SDK Tools.' }
    $env:ANDROID_NDK_HOME = $ndk.FullName
}

cargo ndk -t arm64-v8a -t armeabi-v7a -t x86_64 --platform 24 -o apps/android-tv/app/src/main/jniLibs build --release -p nimbus-ffi
if ($LASTEXITCODE) { exit $LASTEXITCODE }

cargo build -p nimbus-ffi
cargo run -q -p nimbus-ffi --features cli --bin uniffi-bindgen -- generate --library target/debug/nimbus_ffi.dll --language kotlin --no-format --out-dir apps/android-tv/app/src/main/java
if ($LASTEXITCODE) { exit $LASTEXITCODE }

Push-Location apps/android-tv
try {
    if (-not (Test-Path local.properties)) { "sdk.dir=$($env:ANDROID_HOME -replace '\\','/')" | Set-Content local.properties }
    .\gradlew.bat assembleRelease
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
} finally { Pop-Location }
Write-Host 'APK: apps\android-tv\app\build\outputs\apk\release\app-release.apk'
