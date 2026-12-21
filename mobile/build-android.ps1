param(
    [switch]$DebugBuild
)

$ErrorActionPreference = 'Stop'
$repoRoot = Split-Path -Parent $PSScriptRoot
$mobileDir = $PSScriptRoot

# Configure JAVA_HOME (Android Studio JBR 21), ANDROID_HOME, NDK_HOME
if (-not $env:JAVA_HOME) {
    $jbr = "C:\Program Files\Android\Android Studio\jbr"
    if (Test-Path $jbr) { $env:JAVA_HOME = $jbr }
}
if (-not $env:ANDROID_HOME) {
    $sdk = Join-Path $env:LOCALAPPDATA "Android\Sdk"
    if (Test-Path $sdk) { $env:ANDROID_HOME = $sdk }
}
if (-not $env:NDK_HOME) {
    $ndkRoot = Join-Path $env:ANDROID_HOME "ndk"
    if (Test-Path $ndkRoot) {
        $latestNdk = Get-ChildItem $ndkRoot -Directory | Sort-Object Name -Descending | Select-Object -First 1
        if ($latestNdk) { $env:NDK_HOME = $latestNdk.FullName }
    }
}
$env:ANDROID_NDK_HOME = $env:NDK_HOME

Write-Host "JAVA_HOME    = $env:JAVA_HOME"
Write-Host "ANDROID_HOME = $env:ANDROID_HOME"
Write-Host "NDK_HOME     = $env:NDK_HOME"

if (-not (Test-Path $env:NDK_HOME)) {
    throw "Android NDK not found! Install NDK into $env:ANDROID_HOME\ndk"
}

Push-Location $mobileDir
try {
    if (-not (Test-Path (Join-Path $mobileDir "src-tauri\gen\android"))) {
        Write-Host "Initializing Tauri Android project..."
        npx tauri android init
        if ($LASTEXITCODE -ne 0) { throw "tauri android init failed" }
    }

    if ($DebugBuild) {
        Write-Host "Building Debug ARM64 APK..."
        npx tauri android build --apk --debug --target aarch64
        if ($LASTEXITCODE -ne 0) { throw "tauri android build (debug) failed" }
        $apk = Get-ChildItem (Join-Path $mobileDir "src-tauri\gen\android\app\build\outputs\apk") -Recurse -Filter "*.apk" | Select-Object -First 1
        $outDir = Join-Path $repoRoot "dist"
        New-Item -ItemType Directory -Force -Path $outDir | Out-Null
        $dest = Join-Path $outDir "echat-android-arm64-debug.apk"
        Copy-Item -Force $apk.FullName $dest
        Write-Host "APK ready: $dest"
    } else {
        Write-Host "Building Release ARM64 APK..."
        npx tauri android build --apk --target aarch64
        if ($LASTEXITCODE -ne 0) { throw "tauri android build (release) failed" }

        $unsignedApk = Get-ChildItem (Join-Path $mobileDir "src-tauri\gen\android\app\build\outputs\apk\universal\release") -Filter "*.apk" -ErrorAction SilentlyContinue | Select-Object -First 1
        if (-not $unsignedApk) {
            $unsignedApk = Get-ChildItem (Join-Path $mobileDir "src-tauri\gen\android\app\build\outputs\apk") -Recurse -Filter "*release*.apk" | Select-Object -First 1
        }
        if (-not $unsignedApk) { throw "Release APK output not found" }

        $outDir = Join-Path $repoRoot "dist"
        New-Item -ItemType Directory -Force -Path $outDir | Out-Null
        $alignedApk = Join-Path $outDir "echat-android-arm64-aligned.apk"
        $signedApk = Join-Path $outDir "echat-android-arm64.apk"

        $buildTools = Get-ChildItem (Join-Path $env:ANDROID_HOME "build-tools") -Directory | Sort-Object Name -Descending | Select-Object -First 1
        $zipalign = Join-Path $buildTools.FullName "zipalign.exe"
        $apksigner = Join-Path $buildTools.FullName "apksigner.bat"

        $propsPath = Join-Path $mobileDir "key.properties"
        if (-not (Test-Path $propsPath)) {
            throw "Missing key.properties at $propsPath"
        }
        $props = @{}
        Get-Content $propsPath | ForEach-Object {
            if ($_ -match '^([^=]+)=(.*)$') { $props[$matches[1].Trim()] = $matches[2].Trim() }
        }

        if (Test-Path $alignedApk) { Remove-Item -Force $alignedApk }
        & $zipalign -f -p 4 $unsignedApk.FullName $alignedApk
        if ($LASTEXITCODE -ne 0) { throw "zipalign failed" }

        & $apksigner sign `
            --ks $props["storeFile"] `
            --ks-key-alias $props["keyAlias"] `
            --ks-pass ("pass:" + $props["storePassword"]) `
            --key-pass ("pass:" + $props["keyPassword"]) `
            --out $signedApk `
            $alignedApk
        if ($LASTEXITCODE -ne 0) { throw "apksigner sign failed" }

        Remove-Item -Force $alignedApk -ErrorAction SilentlyContinue
        & $apksigner verify --print-certs $signedApk
        if ($LASTEXITCODE -ne 0) { throw "apksigner verify failed" }

        Write-Host "Signed Release APK ready: $signedApk"
    }
} finally {
    Pop-Location
}
