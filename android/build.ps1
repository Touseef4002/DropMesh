# PowerShell 7.3+, JDK 17, SDK 37.0 and NDK r27c.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$root = (Resolve-Path "$PSScriptRoot\..").Path
Set-Location $root
$build = "$root\target\android"
$tools = "$env:ANDROID_HOME\build-tools\37.0.0"
$platform = "$env:ANDROID_HOME\platforms\android-37.0\android.jar"
$bin = "$env:ANDROID_NDK_HOME\toolchains\llvm\prebuilt\windows-x86_64\bin"
$env:PATH = "$env:JAVA_HOME\bin;$env:PATH"
foreach ($file in "$tools\aapt2.exe", $platform, "$bin\llvm-ar.exe", "$env:JAVA_HOME\bin\javac.exe", 'node_modules\hash-wasm\dist\blake3.umd.min.js') {
    if (!(Test-Path -LiteralPath $file)) { throw "Missing build input: $file" }
}
New-Item -ItemType Directory -Force "$root\.tools", "$build\classes", "$build\generated" | Out-Null
$qr = "$root\.tools\zxing-core.jar"
if (!(Test-Path -LiteralPath $qr)) {
    curl.exe -fsSL -o $qr https://repo.maven.apache.org/maven2/com/google/zxing/core/3.5.3/core-3.5.3.jar
}
if ((Get-FileHash $qr).Hash -ne '8D8064C1636FDAEF7189DD9055C7D59950A8940A12F2293956446EC3C109FD82') {
    throw 'Unexpected ZXing archive checksum'
}

foreach ($arch in 'aarch64','x86_64') {
    $abi = if ($arch -eq 'aarch64') { 'arm64-v8a' } else { 'x86_64' }
    $triple = "$arch-linux-android"
    $target = $triple.Replace('-', '_')
    $prefix = 'CARGO_TARGET_' + $target.ToUpperInvariant()
    $cc = "$bin\$($triple)26-clang.cmd"
    Set-Item "Env:CC_$target" $cc
    Set-Item "Env:AR_$target" "$bin\llvm-ar.exe"
    Set-Item "Env:$($prefix)_LINKER" $cc
    Set-Item "Env:$($prefix)_RUSTFLAGS" '-C link-arg=-Wl,-z,max-page-size=16384'
    cargo build --lib --locked --release --target $triple
    New-Item -ItemType Directory -Force "$build\lib\$abi" | Out-Null
    Copy-Item -LiteralPath "target\$triple\release\libdropmesh.so" -Destination "$build\lib\$abi"
}

& "$tools\aapt2.exe" compile --dir android\res -o "$build\resources.zip"
& "$tools\aapt2.exe" link -I $platform --manifest android\AndroidManifest.xml --java "$build\generated" -A android\assets -o "$build\base.apk" "$build\resources.zip"
javac -encoding UTF-8 -source 8 -target 8 -bootclasspath "$tools\core-lambda-stubs.jar;$platform" -classpath $qr -d "$build\classes" "$build\generated\app\dropmesh\R.java" android\HostActivity.java
jar --create --file "$build\app.jar" -C "$build\classes" .
& "$tools\d8.bat" --min-api 26 --lib $platform --output $build "$build\app.jar" $qr
jar --update --no-compress --file "$build\base.apk" -C $build classes.dex -C $build lib
& "$tools\zipalign.exe" -f -P 16 4 "$build\base.apk" "$build\aligned.apk"
$key = "$root\.tools\dropmesh-debug.jks"
if (!(Test-Path -LiteralPath $key)) {
    keytool -genkeypair -keystore $key -storepass android -keypass android -alias androiddebugkey -keyalg RSA -keysize 2048 -validity 3650 -dname 'CN=DropMesh Local Debug'
}
$apk = "$build\DropMesh-debug.apk"
& "$tools\apksigner.bat" sign --ks $key --ks-pass pass:android --out $apk "$build\aligned.apk"
& "$tools\apksigner.bat" verify --verbose $apk
& "$tools\zipalign.exe" -c -P 16 4 $apk
Write-Output $apk
