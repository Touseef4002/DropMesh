param([switch]$Test)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location "$PSScriptRoot\.."
cargo build --locked --release --bin dropmesh
$framework = "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319"
$dir = "$PWD\target\windows"
New-Item -ItemType Directory -Force $dir | Out-Null
Copy-Item target\release\dropmesh.exe "$dir\DropMesh.Host.exe"
Copy-Item windows\qrcodegen-LICENSE.txt $dir
$flags = @('/nologo','/platform:x64','/optimize+', '/codepage:65001',
    "/lib:$framework\WPF", '/r:WindowsBase.dll,PresentationCore.dll,PresentationFramework.dll,System.Xaml.dll',
    '/resource:windows\Host.xaml,Host.xaml')
& "$framework\csc.exe" @flags /target:winexe "/out:$dir\DropMesh.exe" windows\Desktop.cs
Write-Output "$dir\DropMesh.exe"
if ($Test) {
    & "$framework\csc.exe" @flags /main:DesktopTest "/out:$dir\DesktopTest.exe" windows\Desktop.cs tests\DesktopTest.cs
    & "$dir\DesktopTest.exe"
}
Compress-Archive -LiteralPath "$dir\DropMesh.exe","$dir\DropMesh.Host.exe","$dir\qrcodegen-LICENSE.txt" -DestinationPath "$PWD\target\DropMesh-Windows-x64.zip" -Force
