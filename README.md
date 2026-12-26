# DropMesh

DropMesh transfers files over a local HTTPS connection. Pair one browser or installed Windows or Android client with a Windows desktop, Android or command-line host. The host offers one file and can accept one upload. Each file can be up to 1 GiB. Use disposable test data on an isolated LAN.

## Find nearby hosts

While an invitation is open, DropMesh advertises a temporary service on the selected local network. Other devices can see the address, port and protocol version. On a second PC, run `target/release/dropmesh.exe --nearby LOCAL_IPV4` with that PC’s private IPv4 address. The search takes three seconds. If multicast is blocked, use the address shown by the host. Check the host’s identity before sharing an invitation.

## Windows desktop app

The x64 desktop app can host or join one session. It uses the Windows .NET Framework 4.8 WPF runtime. To build from the repository root, use PowerShell 7.3+, Rust stable with a working Windows linker, Node.js and npm.

Choose **Join to receive** and a destination, or **Join to send** and a file. Select the local interface and **Find nearby** or enter the host’s IPv4 address and port. Enter its 32-character invitation and choose **Join session**. Compare every fingerprint group with the host’s screen before approving. If any group differs or the host has no fingerprint, decline. Compare the six digits and approve on the host. Review the offer on the receiver. Each native transfer ends the session automatically. To resume, pair again and use the same original file and receiving path.

To build the Windows app, run the following commands.

```powershell
npm ci --ignore-scripts
./windows/build.ps1
./target/windows/DropMesh.exe
```

Keep `DropMesh.Host.exe` beside `DropMesh.exe`. The build also produces `target/DropMesh-Windows-x64.zip`. Extract the whole archive before opening the app. Both executables are unsigned development builds.

1. Drop one local file on **File to share**, or choose it with the keyboard. Each direction supports a file up to 1 GiB. Check the incoming path. The default is `%LOCALAPPDATA%\DropMesh\Inbox\received.bin`. Use a new name for another upload or reuse the earlier path for recovery.
2. Choose the private IPv4 address on your shared network. Select the matching PEM leaf certificate and private key. The browser must already trust your certificate. See **Safari trust and acceptance** below. The loopback address works only on this PC.
3. Choose **Start session**. Scan the QR on the other device or enter the shown HTTPS address and one-use invitation within two minutes. Compare the six digits before approving. A declined pairing needs a fresh session.
4. The paired browser can download the offered copy. Approve or decline incoming files separately. The window reports verified upload bytes and offers **Open location** after a successful save. The browser controls pause, resume and cancellation. **Stop sharing** or closing the window ends the session.

For the desktop control test run `./windows/build.ps1 -Test` with OpenSSL on the path. For the 100 MB Chrome test run `node tests/browser.mjs --release --desktop` after building. The latter tests the host process protocol, including the case where the desktop closes its input pipe.

## Android app

Choose **Receive** to save an offer or **Send** to pick a local document. Use **Find nearby hosts** or enter the IP address and port shown on the host. Enter the invitation and tap **Join session**. Check every fingerprint group, then match the six digits on the host. The receiver must approve the file. Keep DropMesh open until completion. Received files stay in private storage until you choose **Save a copy** and the exported copy passes verification.

Choose **Host** to start a session with a certificate. The following steps cover building the APK and hosting for a browser.

The trial APK supports ARM64 and x86-64, requires Android 8 or later and targets Android 17. Use PowerShell 7.3+, JDK 17, Rust stable, Node.js, Android SDK Platform 37.0, Build Tools 37.0.0 and NDK r27c on Windows. Set `JAVA_HOME`, `ANDROID_HOME` and `ANDROID_NDK_HOME` to the installed directories. From the repository root run the following.

```powershell
npm ci --ignore-scripts
rustup target add aarch64-linux-android x86_64-linux-android
./android/build.ps1
```

The build verifies the signature and native library alignment of `target/android/DropMesh-debug.apk`. It uses a local debug signing key in `.tools`. Keep that directory private. There is no production signing key. Install the APK on your own test device using the system installer or `adb install -r target/android/DropMesh-debug.apk`.

1. Check the address shown in DropMesh. Follow the Safari trust instructions below. On the signing machine, package the host's leaf certificate and matching key with `openssl pkcs12 -export -in host.pem -inkey host.key -out host.p12`. Enter a strong, unique export password. Transfer the protected bundle to the intended host only. Never include the CA private key.
2. Choose the bundle and a local file in DropMesh, enter the password and tap **Start session**. Allow local network access when prompted. Keep DropMesh visible. Leaving the activity stops sharing.
3. Scan the QR code or open the local HTTPS address and enter the invitation manually. Tap **Request connection**. Compare the six digits and approve on Android. If the certificate is untrusted, stop and repair the trust setup.
4. In the browser, download and check the saved copy. To send a file back, use **Send file** and approve the offer on Android. Wait for verification before ending the session.
5. Choose **Stop session**, then **Save a copy**. The Android app keeps the verified upload across restarts until it reads back a matching export or you explicitly discard it. If export fails, check for partial files before retrying.

To check interruption handling, press Home while a pairing dialog is open. The pending request should fail. Return to DropMesh, start a new session and confirm that it requires a fresh approval. After an upload, cancel the save picker once and check that **Save a copy** remains available.

The Android 11 emulator rejected a default OpenSSL 3 PKCS#12 bundle. The test used a disposable compatibility bundle with `-keypbe PBE-SHA1-3DES -certpbe PBE-SHA1-3DES -macalg sha1 -iter 100000`. These are legacy settings for short-lived test identities only. Prefer the default format wherever supported. Delete the trial bundle after testing.

### Test Android document streams

The app prepares a temporary copy before showing the invitation. It checks available space for known sizes and enforces the 1 GiB cap while reading. If the document changes size or its provider reports an error, save a local copy and select it again. A provider that ends silently without declaring a length cannot be checked for truncation.

With OpenSSL and ADB on the path, install the matching debug APK on a dedicated emulator and run `./tests/android/streams.ps1 -Serial emulator-5554` using its actual serial. The script builds a separate instrumentation APK with a disposable test certificate. It exercises the installed host with known and unknown lengths, an early end and a provider error. It also checks the Host, Receive and Send controls. It does not change the system trust store.

## Run the automated trial

Use Rust stable with a working native C toolchain, Node.js 22 or later, OpenSSL 3 and Chrome. From the project root run these commands in PowerShell.

```powershell
npm ci --ignore-scripts
cargo build --locked
cargo test --locked
node tests/browser.mjs
```

The browser test starts a loopback host, generates a disposable certificate and transfers two different 100 MB files. It also pauses, cancels, interrupts the upload, kills and restarts the host, then checks that only the remaining bytes are sent. It drops the final success response and confirms the saved file both before and after another host restart. It checks an untrusted connection fails, validates the server using the test certificate in Node and pins its key in an isolated Chrome session. It makes no changes to your trust store. Set `$env:BROWSER = 'msedge'` to use Edge instead. Test files are removed on exit.

## Run a session

Use an existing private folder with enough space for a snapshot and a staged upload. Supply a PEM certificate valid for the host's current private IPv4 address and its matching private key. Replace the example address and paths with your own. For a new upload the last argument must be an unused file path. Reuse the exact path when confirming an earlier save.

```powershell
cargo run --locked -- 192.168.1.20:8443 lab/host.pem lab/host.key lab/offer.bin lab/received.bin
```

1. Open the printed HTTPS address on the second device. Stop if the browser displays a certificate warning.
2. Enter the host's invitation within two minutes. Check that the six digits match on both screens before typing `yes` at the host. Restart the host if the invitation expires or is rejected.
3. Choose **Download**, save locally and use **Check saved file** to compare the saved copy with the offered BLAKE3 digest. The browser computes it locally.
4. Choose a file under **Send to host**. Approve its name and size on the host. The host checks every chunk and the full staged file before saving under the host-selected name.
5. Choose **Disconnect** or press Ctrl+C on the host. Start a new session with a new output path for another upload. The OS releases the temporary offer copy when the host exits, including after forced termination. Interrupted uploads remain available for recovery.

## Optional Android ARM64 command line

For a terminal executable, point `ANDROID_NDK_HOME` at an extracted Android NDK. The tested cross-build used r27c and API 26. See the [NDK toolchain guide](https://developer.android.com/ndk/guides/other_build_systems).

```powershell
rustup target add aarch64-linux-android
$bin = "$env:ANDROID_NDK_HOME\toolchains\llvm\prebuilt\windows-x86_64\bin"
$env:CC_aarch64_linux_android = "$bin\aarch64-linux-android26-clang.cmd"
$env:AR_aarch64_linux_android = "$bin\llvm-ar.exe"
$env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = $env:CC_aarch64_linux_android
cargo build --locked --release --target aarch64-linux-android
```

For a standalone trial, use an on-device terminal that permits native executables in its private home directory. Copy `target/aarch64-linux-android/release/dropmesh` there with the test file and that host's leaf certificate and key. Keep the private key out of shared storage. From that private directory run the following with the device's own address.

```sh
chmod 700 dropmesh
chmod 600 host.key
./dropmesh 192.168.1.21:8443 host.pem host.key offer.bin received.bin
```

Keep the terminal in the foreground. Record a blocked run if the device disallows execution or network access. An ADB session controlled by a PC cannot establish the PC-off requirement.

## Safari trust and acceptance

Use a dedicated owner-controlled test CA on a separate signing machine. Keep its signing key off every host. Issue a short-lived server certificate per device with its exact IP in the IP subject alternative name. Use a reserved address for the initial trial. After an address change, check the old certificate fails on the new address, then issue a matching certificate and retest. This prototype has no hostname discovery.

Only the public root certificate goes to the iPad. Verify its SHA-256 fingerprint through a separate trusted channel. A trusted root can authorize other sites on the device. Only proceed with the owner's consent and a root they control. Follow [Apple's trust instructions](https://support.apple.com/en-in/102390). After testing, turn off full trust and remove the test profile under Settings → General → VPN & Device Management. Never dismiss a browser trust error to continue.

With the router's internet connection unplugged and Windows off, repeat the 100 MB round trip on both Android hosts. Save to **On My iPad**, verify both saved files, record device and OS versions and repeat after changing the address. Record the result separately for Windows hosting. See [HANDOFF.md](HANDOFF.md) for current evidence.

## Resume an upload

Choose **Pause** to stop after the current chunk and see when progress expires. **Resume** checks the file again and requests host approval. **Cancel upload** removes the partial file. If the last chunk was already saved, the completed file stays on the host. When a different file conflicts with a checkpoint, cancel the previous upload and approve its removal on the host before sending the replacement.

Keep the same private working directory and receiving path. If the host restarted, use the new invitation and pair again. Select the original file, send it and approve it on the host. DropMesh checks its name, size and BLAKE3 digest and requests only missing or damaged chunks. The host keeps progress for 24 hours after the last new chunk. Leave the `.dropmesh.sqlite3` sidecar and `.part` file together. Cleanup while the host is stopped runs when that destination is reopened.

## Check a lost upload confirmation

If the browser loses the connection near 100%, choose **Resume**. If the host stopped, reopen the same destination on Windows. On Android, choose **Reconnect to confirm upload** before exporting or discarding the private copy. Start the session, pair again, select the original file and send it. Approve **Confirm previously saved** on the host.

For 24 hours after a save, DropMesh can use its local receipt to check the original name, size and digest against the saved file. A match shows **Already saved and verified** without sending the contents again. Keep the SQLite sidecar with the saved file. An expired or missing receipt, a changed file or an exported Android copy requires checking the saved file manually.

## Current limits

The client, font and WebAssembly hashing code ship inside the executable. No CDN or runtime Node.js process is needed. The Android app hosts a session and uses ZXing for QR generation. A persistent queue and a production security review are still pending.

[Architecture](ARCHITECTURE.md) · [Public Sans licence](web/OFL.txt) · [hash-wasm licence](https://github.com/Daninet/hash-wasm/blob/master/LICENSE) · [ZXing licence](android/assets/ZXing-LICENSE.txt)
