param(
    [string]$AndroidSdk = "D:\androidsdk",
    [string]$BuildToolsVersion = "36.0.0",
    [string]$PlatformVersion = "android-36",
    [string]$JavaHome = "D:\jdk-17.0.2",
    [string]$BundletoolJar = "D:\androidsdk\bundletool.jar",
    [string]$Keystore = "",
    [string]$StorePass = "android",
    [string]$KeyAlias = "tetherdebug",
    [string]$KeyPass = "android",
    [string]$VersionName = "0.1.17"
)

$ErrorActionPreference = "Stop"

$Root = Resolve-Path "$PSScriptRoot\.."
$BuildTools = "$AndroidSdk\build-tools\$BuildToolsVersion"
$AndroidJar = "$AndroidSdk\platforms\$PlatformVersion\android.jar"
$OutDir = "$Root\dist"
$WorkDir = "$PSScriptRoot\build_aab"
$ClassesDir = "$WorkDir\classes"
$DexDir = "$WorkDir\dex"
$BaseDir = "$WorkDir\base"
$MipmapDst = "$PSScriptRoot\res\mipmap-xxxhdpi"
$SoPath = "$Root\target\aarch64-linux-android\release\libtether_android.so"

if (-not (Test-Path $BundletoolJar)) { throw "bundletool.jar not found: $BundletoolJar" }
if (-not (Test-Path $SoPath)) { throw "Native library missing: $SoPath (run build.ps1 first to compile Rust)" }
if (-not (Test-Path $AndroidJar)) { throw "android.jar not found: $AndroidJar" }

$env:JAVA_HOME = $JavaHome
$env:PATH = "$JavaHome\bin;$env:PATH"

if ([string]::IsNullOrWhiteSpace($Keystore)) {
    $Keystore = "$PSScriptRoot\keystore\tether-debug.keystore"
}
if (-not (Test-Path $Keystore)) { throw "Keystore not found: $Keystore" }

Write-Host "[1/5] Preparing workspace & compiling Java -> dex..."
if (Test-Path $WorkDir) { Remove-Item $WorkDir -Recurse -Force }
New-Item -ItemType Directory -Force -Path $OutDir, $WorkDir, $ClassesDir, $DexDir, $BaseDir, $MipmapDst | Out-Null
Copy-Item "$Root\assets\icon.png" "$MipmapDst\ic_launcher.png" -Force

$JavaFiles = Get-ChildItem -Recurse -Filter "*.java" "$PSScriptRoot\src" | Select-Object -ExpandProperty FullName
& "$JavaHome\bin\javac.exe" -encoding UTF-8 -source 11 -target 11 -cp $AndroidJar -d $ClassesDir $JavaFiles
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$ClassFiles = Get-ChildItem -Recurse -Filter "*.class" $ClassesDir | Select-Object -ExpandProperty FullName
& "$BuildTools\d8.bat" --lib $AndroidJar --min-api 26 --output $DexDir $ClassFiles
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "[2/5] Linking proto-format resources with aapt2..."
$CompiledRes = "$WorkDir\compiled_res.zip"
$ProtoApk = "$WorkDir\proto.apk"
& "$BuildTools\aapt2.exe" compile --dir "$PSScriptRoot\res" -o $CompiledRes
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

& "$BuildTools\aapt2.exe" link `
    --proto-format `
    -o $ProtoApk `
    -I $AndroidJar `
    --manifest "$PSScriptRoot\AndroidManifest.xml" `
    --min-sdk-version 26 `
    --target-sdk-version 36 `
    $CompiledRes
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "[3/5] Assembling AAB base module (manifest, resources.pb, res, dex, lib)..."
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
[System.IO.Compression.ZipFile]::ExtractToDirectory($ProtoApk, $BaseDir)

New-Item -ItemType Directory -Force -Path "$BaseDir\manifest", "$BaseDir\dex", "$BaseDir\lib\arm64-v8a" | Out-Null
Move-Item "$BaseDir\AndroidManifest.xml" "$BaseDir\manifest\AndroidManifest.xml" -Force
Copy-Item "$DexDir\classes.dex" "$BaseDir\dex\classes.dex" -Force
Copy-Item $SoPath "$BaseDir\lib\arm64-v8a\libtether_android.so" -Force

# Build base.zip with POSIX forward-slash entry paths (required by bundletool)
$BaseZip = "$WorkDir\base.zip"
$Zip = [System.IO.Compression.ZipFile]::Open($BaseZip, [System.IO.Compression.ZipArchiveMode]::Create)
Get-ChildItem -Recurse -File $BaseDir | ForEach-Object {
    $rel = $_.FullName.Substring($BaseDir.Length + 1).Replace('\', '/')
    [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($Zip, $_.FullName, $rel, [System.IO.Compression.CompressionLevel]::Optimal) | Out-Null
}
$Zip.Dispose()

Write-Host "[4/5] Building & signing App Bundle with bundletool + jarsigner..."
$FinalAab = "$OutDir\Tether-$VersionName-arm64-v8a.aab"
if (Test-Path $FinalAab) { Remove-Item $FinalAab -Force }

& "$JavaHome\bin\java.exe" -jar $BundletoolJar build-bundle --modules=$BaseZip --output=$FinalAab
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

& "$JavaHome\bin\jarsigner.exe" -sigalg SHA256withRSA -digestalg SHA-256 -keystore $Keystore -storepass $StorePass -keypass $KeyPass $FinalAab $KeyAlias
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "[5/5] Validating App Bundle with bundletool..."
& "$JavaHome\bin\java.exe" -jar $BundletoolJar validate --bundle=$FinalAab
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Get-Item $FinalAab | Select-Object FullName, Length, LastWriteTime
