param(
    [string]$AndroidSdk = "D:\androidsdk",
    [string]$NdkVersion = "27.0.12077973",
    [string]$BuildToolsVersion = "36.0.0",
    [string]$PlatformVersion = "android-36",
    [string]$JavaHome = "D:\jdk-17.0.2",
    [switch]$SkipRustBuild
)

$ErrorActionPreference = "Stop"

$Root = Resolve-Path "$PSScriptRoot\.."
$BuildTools = "$AndroidSdk\build-tools\$BuildToolsVersion"
$AndroidJar = "$AndroidSdk\platforms\$PlatformVersion\android.jar"
$NdkBin = "$AndroidSdk\ndk\$NdkVersion\toolchains\llvm\prebuilt\windows-x86_64\bin"
$OutDir = "$Root\dist"
$WorkDir = "$PSScriptRoot\build"
$ClassesDir = "$WorkDir\classes"
$DexDir = "$WorkDir\dex"
$LibDst = "$WorkDir\apk_stage\lib\arm64-v8a"
$MipmapDst = "$PSScriptRoot\res\mipmap-xxxhdpi"

if (-not (Test-Path $AndroidJar)) { throw "android.jar not found: $AndroidJar" }
if (-not (Test-Path "$BuildTools\aapt2.exe")) { throw "aapt2 not found in $BuildTools" }

$env:JAVA_HOME = $JavaHome
$env:PATH = "$JavaHome\bin;$env:PATH"

if (-not $SkipRustBuild) {
    Write-Host "[1/6] Building libtether_android.so (aarch64-linux-android, release)..."
    $env:CC_aarch64_linux_android = "$NdkBin\aarch64-linux-android26-clang.cmd"
    $env:CXX_aarch64_linux_android = "$NdkBin\aarch64-linux-android26-clang++.cmd"
    $env:AR_aarch64_linux_android = "$NdkBin\llvm-ar.exe"
    $env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = "$NdkBin\aarch64-linux-android26-clang.cmd"
    $env:CARGO_TARGET_AARCH64_LINUX_ANDROID_AR = "$NdkBin\llvm-ar.exe"
    $env:CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS = "-C link-arg=-Wl,-z,max-page-size=16384 -C link-arg=-Wl,-z,common-page-size=16384"
    Push-Location $Root
    cargo build --release --target aarch64-linux-android -p tether-android
    if ($LASTEXITCODE -ne 0) { Pop-Location; exit $LASTEXITCODE }
    Pop-Location
}

$SoPath = "$Root\target\aarch64-linux-android\release\libtether_android.so"
if (-not (Test-Path $SoPath)) { throw "Native library missing: $SoPath" }

Write-Host "[2/6] Preparing resources & icon..."
if (Test-Path $WorkDir) { Remove-Item $WorkDir -Recurse -Force }
New-Item -ItemType Directory -Force -Path $OutDir, $WorkDir, $ClassesDir, $DexDir, $LibDst, $MipmapDst | Out-Null
Copy-Item "$Root\assets\icon.png" "$MipmapDst\ic_launcher.png" -Force

Write-Host "[3/6] Compiling Java UI sources (javac -> d8)..."
$JavaFiles = Get-ChildItem -Recurse -Filter "*.java" "$PSScriptRoot\src" | Select-Object -ExpandProperty FullName
& "$JavaHome\bin\javac.exe" -encoding UTF-8 -source 11 -target 11 -cp $AndroidJar -d $ClassesDir $JavaFiles
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$ClassFiles = Get-ChildItem -Recurse -Filter "*.class" $ClassesDir | Select-Object -ExpandProperty FullName
& "$BuildTools\d8.bat" --lib $AndroidJar --min-api 26 --output $DexDir $ClassFiles
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "[4/6] Compiling and linking APK resources with aapt2..."
$CompiledRes = "$WorkDir\compiled_res.zip"
$UnsignedApk = "$WorkDir\tether-unsigned.apk"
& "$BuildTools\aapt2.exe" compile --dir "$PSScriptRoot\res" -o $CompiledRes
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

& "$BuildTools\aapt2.exe" link `
    -o $UnsignedApk `
    -I $AndroidJar `
    --manifest "$PSScriptRoot\AndroidManifest.xml" `
    --min-sdk-version 26 `
    --target-sdk-version 36 `
    $CompiledRes
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "[5/6] Packaging classes.dex & libtether_android.so, aligning APK..."
Copy-Item $SoPath "$LibDst\libtether_android.so" -Force

Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
$Zip = [System.IO.Compression.ZipFile]::Open($UnsignedApk, [System.IO.Compression.ZipArchiveMode]::Update)

$DexEntry = $Zip.CreateEntry("classes.dex", [System.IO.Compression.CompressionLevel]::Fastest)
$DexIn = [System.IO.File]::OpenRead("$DexDir\classes.dex")
$DexOut = $DexEntry.Open()
$DexIn.CopyTo($DexOut)
$DexOut.Close()
$DexIn.Close()

$SoEntry = $Zip.CreateEntry("lib/arm64-v8a/libtether_android.so", [System.IO.Compression.CompressionLevel]::NoCompression)
$SoIn = [System.IO.File]::OpenRead("$LibDst\libtether_android.so")
$SoOut = $SoEntry.Open()
$SoIn.CopyTo($SoOut)
$SoOut.Close()
$SoIn.Close()
$Zip.Dispose()

$AlignedApk = "$WorkDir\tether-aligned.apk"
& "$BuildTools\zipalign.exe" -f -p 4 $UnsignedApk $AlignedApk
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "[6/6] Signing & verifying APK (persistent keystore)..."
$KeystoreDir = "$PSScriptRoot\keystore"
$Keystore = "$KeystoreDir\tether-debug.keystore"
if (-not (Test-Path $Keystore)) {
    New-Item -ItemType Directory -Force -Path $KeystoreDir | Out-Null
    Write-Host "Generating persistent keystore at $Keystore ..."
    & "$JavaHome\bin\keytool.exe" -genkeypair -v -keystore $Keystore -storepass android -alias tetherdebug -keypass android -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=Tether Android,O=Tether,C=US" | Out-Null
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} else {
    Write-Host "Reusing persistent keystore: $Keystore"
}

$FinalApk = "$OutDir\Tether-0.1.17-arm64-v8a.apk"
& "$BuildTools\apksigner.bat" sign --ks $Keystore --ks-pass pass:android --key-pass pass:android --ks-key-alias tetherdebug --out $FinalApk $AlignedApk
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

& "$BuildTools\apksigner.bat" verify --print-certs --verbose $FinalApk
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Get-Item $FinalApk | Select-Object FullName, Length, LastWriteTime
