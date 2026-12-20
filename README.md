# DropMesh

DropMesh transfers files over a local HTTPS connection. This first prototype pairs one browser with a command-line host. The host offers one file and can accept one upload. Each file can be up to 1 GiB. Use disposable test data on an isolated LAN.

## Run the automated trial

Use Rust stable with a working native C toolchain, Node.js 22 or later, OpenSSL 3 and Chrome. From the project root run these commands in PowerShell.

```powershell
npm ci --ignore-scripts
cargo build --locked
cargo test --locked
node tests/browser.mjs
```

The browser test starts a loopback host, generates a disposable certificate and transfers two different 100 MB files. It checks an untrusted connection fails, validates the server using the test certificate in Node and pins its key in an isolated Chrome session. It makes no changes to your trust store. Set `$env:BROWSER = 'msedge'` to use Edge instead. Test files are removed on exit.

## Run a session

Use an existing private folder with enough space for a snapshot and a staged upload. Supply a PEM certificate valid for the host's current private IPv4 address and its matching private key. Replace the example address and paths with your own. The last argument must be a new file.

```powershell
cargo run --locked -- 192.168.1.20:8443 lab/host.pem lab/host.key lab/offer.bin lab/received.bin
```

1. Open the printed HTTPS address on the second device. Stop if the browser displays a certificate warning.
2. Enter the host's invitation within two minutes. Check that the six digits match on both screens before typing `yes` at the host. Restart the host if the invitation expires or is rejected.
3. Choose **Download**, save locally and use **Check saved file** to compare the saved copy with the offered BLAKE3 digest. The browser computes it locally.
4. Choose a file under **Send to host**. Approve its name and size on the host. The host checks every chunk and the full staged file before saving under the host-selected name.
5. Choose **Disconnect** or press Ctrl+C on the host. Start a new session with a new output path for another upload. An abrupt process kill can leave temporary copies in the working folder.

## Android ARM64 trial

This build produces a terminal executable. An Android app and storage picker are still pending. On Windows, point `ANDROID_NDK_HOME` at an extracted Android NDK. The tested cross-build used r27c and API 26. See the [NDK toolchain guide](https://developer.android.com/ndk/guides/other_build_systems).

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

## Current limits

The client, font and WebAssembly hashing code ship inside the executable. No CDN or runtime Node.js process is needed. Interrupted uploads restart from zero. There is no persistent queue, discovery, QR pairing, installed application shell or production security review yet.

[Architecture](ARCHITECTURE.md) · [Public Sans licence](web/OFL.txt) · [hash-wasm licence](https://github.com/Daninet/hash-wasm/blob/master/LICENSE)
