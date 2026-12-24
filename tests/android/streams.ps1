# Run against a dedicated emulator with the matching debug APK already installed.
param([Parameter(Mandatory)][ValidatePattern('^emulator-\d+$')][string]$Serial)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location "$PSScriptRoot\..\.."
$tools = "$env:ANDROID_HOME\build-tools\37.0.0"
$platform = "$env:ANDROID_HOME\platforms\android-37.0\android.jar"
$build = "$PWD\target\stream-test"
New-Item -ItemType Directory -Force "$build\classes", "$build\assets" | Out-Null
openssl req -x509 -newkey rsa:2048 -nodes -keyout "$build\key.pem" -outform DER -out "$build\assets\cert.der" -days 1 -subj /CN=localhost 2>$null
openssl pkcs8 -topk8 -nocrypt -in "$build\key.pem" -outform DER -out "$build\assets\key.der"
& "$tools\aapt2.exe" link -I $platform --manifest tests\android\AndroidManifest.xml -A "$build\assets" -o "$build\test.apk"
javac -source 8 -target 8 -bootclasspath "$tools\core-lambda-stubs.jar;$platform" -classpath target\android\app.jar -d "$build\classes" tests\android\StreamTest.java
jar --create --file "$build\tests.jar" -C "$build\classes" .
& "$tools\d8.bat" --min-api 26 --lib $platform --classpath target\android\app.jar --output $build "$build\tests.jar"
jar --update --file "$build\test.apk" -C $build classes.dex
& "$tools\apksigner.bat" sign --ks .tools\dropmesh-debug.jks --ks-pass pass:android --out "$build\signed.apk" "$build\test.apk"
adb -s $Serial install -r "$build\signed.apk"
$result = adb -s $Serial shell am instrument -w app.dropmesh.streamtest/app.dropmesh.StreamTest
$result
if (!($result -match 'streams=PASS')) { throw 'Android stream checks failed' }
