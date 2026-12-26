# DropMesh handoff

Updated 2026-12-26 | [Public repository](https://github.com/Touseef4002/DropMesh) | `main`

## Where to resume

Installed Windows and Android clients can now find a host or enter its address and port, compare the certificate fingerprint, pair and transfer one file. Next run a physical Windows and Android trial on a private LAN. Test discovery in each direction, refusal of a mismatched fingerprint and manual entry with multicast suppressed. Check that going into the background stops Android joining. Repeat an interrupted native download with the same destination within 24 hours.

The Windows companion can join a host using `--join IP:PORT receive PATH` or `--join IP:PORT send PATH`. Its first stdin line is the invitation. Run `node tests/peer.mjs --release` after building to test both directions. The native client checks an approved leaf certificate, pairs with six digits, transfers one file and disconnects. The WPF test passed with two windows, including discovery, manual entry, matching fingerprints, both directions and verified saves. Android hosts display the same fingerprint below the invitation.

The shared host now advertises pending invitations on the selected interface. Run `target/debug/dropmesh.exe --nearby LOCAL_IPV4` from another device. The Windows multicast loopback test found the host and confirmed withdrawal. Keep manual entry available when multicast fails. Test live Android Wi-Fi multicast and cross-device withdrawal on a private LAN.

Build the x64 Windows desktop host with `./windows/build.ps1 -Test`. Launch `target/windows/DropMesh.exe` beside `DropMesh.Host.exe` or extract `target/DropMesh-Windows-x64.zip`. The WPF shell uses the Rust host through private pipes. The Windows release passed the 100 MB Chrome trial in both terminal and desktop modes, including progress after resume and shutdown on pipe closure. Run `node tests/browser.mjs --release --desktop` after rebuilding the release host. Next test the Windows window with a second device on a private LAN and repeat the Android and iPad trials below.

The Windows executable (`target/release/dropmesh.exe`) and Android debug APK include resumable uploads and lost confirmation recovery. Next repeat the interruption trial on real Android hosts and iPad Safari. Pause near 40%, stop the host, restart with the same receiving path and pair again. Reselect the original file within 24 hours, approve the offer and confirm the saved copy. Also try a different file with the same name and size. Check that the original checkpoint survives a rejected replacement.

For the final response test, disconnect the sender just as the host reports a verified save. Keep the verified Android copy in private storage. Use **Reconnect to confirm upload**, start the session and pair again. Reselect the original file and approve confirmation. Expect **Already saved and verified** with no more chunk requests. Then export normally.

Build and run the Android host using [README.md](README.md). The local test APK is `target/android/DropMesh-debug.apk`. Keep signing material and device credentials out of Git. The original `DropMesh-PRD.md` is local and untracked. Its sections 5 and 9 define the first feasibility trial.

1. Install on the Android phone and tablet. Record the OS, network permission outcome, local address, certificate format and Safari trust setup. Test permission denial and recovery on Android 17.
2. With the router offline and Windows off, run a 100 MB transfer in both directions between each Android host and iPad Safari. Scan the QR code, check the six digits, use local storage and compare saved copies. Test manual entry separately.
3. Retest after an address change, certificate mismatch and multicast suppression. Record Windows hosting separately. The full release matrix covers 12 directions and 18 combinations of host and direction.
4. Next test the picker with a real third-party document provider and repeat the browser restart trial against the Android APK. Run the emulator stream checks in [README.md](README.md) after changes to the Android source reader. Preserve verified private files until export succeeds or the owner explicitly discards them.

## Verified on the development machine

- An Android 11 x86-64 emulator joined the Windows release host over ADB reverse forwarding. The manual address, host fingerprint, six-digit code and receive approval led to a verified 9,000,001-byte save. Export to Downloads produced a numbered file with the same SHA-256. Selecting that file through the picker and joining a new host in Send mode returned a byte-for-byte match. With no multicast peers the search returned to manual entry and retained the typed endpoint. Real Wi-Fi discovery is untested.

- Native Windows loopback tests passed in both directions for rejection, an empty file and 9,000,001 bytes. Rejecting the fingerprint left the invitation usable. A unit test checked a changed leaf. The release desktop Chrome trial passed with the new protocol.

- The packaged Windows launcher opened. The WPF test exercised validation, pairing, offer rejection, a Unicode filename, download, verified receipt, restart and stopping during a pending approval. A local ZXing check decoded the rendered QR to a loopback HTTPS invitation. No physical QR scan or screen reader test has run. The native file picker, drag gesture and Explorer launch still need manual checks.

- The Android trial APK targets SDK 37 with minimum 26. It contains ARM64 and x86-64 libraries built with NDK r27c. APK signature and 16 KiB ZIP alignment checks passed.
- All nine Rust tests ran on Android 11 x86-64 via ADB, including the SQLite restart, integrity and cleanup tests. The rebuilt APK installed and its host activity launched on a disposable emulator. A full browser restart trial against the Android APK is still pending.
- Android instrumentation passed four reliable pipe cases on the Android 11 x86-64 emulator. The native host accepted a complete stream with and without a declared size and rejected both an early end with a declared size and a provider error without a size. The fixture bypasses the picker and stops at host readiness.
- In the earlier Android 11 x86-64 emulator trial, selected a certificate and local document with the Android picker. The default OpenSSL 3 bundle failed to import. A disposable compatibility bundle worked. The app displayed an invitation and accepted the matching code through a native dialog.
- A Windows HTTPS test client used an ADB connection to the emulator. The host served 100,000,000 bytes that matched the original and accepted a different 100,000,000-byte upload after approval. Forced app restart after disconnect preserved the verified upload. Export to Downloads passed readback and an independent SHA-256 comparison.
- Sending the activity to the background during a pairing dialog rejected the pending request. A new session then passed the two 100 MB transfers again. Cancelling the save picker retained the verified copy. Retrying with an existing name created a numbered copy in Downloads, and both saved files matched the upload.
- The Windows Chrome trial paused, resumed and cancelled an upload, then interrupted a fresh 100,000,000-byte upload after ten acknowledged 4 MiB chunks. After process termination and restart, the old cookie failed and a same-name, same-size file with changed contents was rejected. The original sent exactly 58,056,960 more bytes across 14 chunks. The saved SHA-256 matched. No acknowledged chunk was retransmitted.
- The same Chrome trial delivered the final chunk but withheld the 201 response from the browser. Reoffering the file confirmed the existing save twice, both immediately and after another forced host restart. Across both interruptions only 24 chunks reached the host. Rust tests also cover expiry, tampered output, a mismatched offer and interruption on either side of publication.
- On Windows, all nine Rust tests, formatting and Clippy passed. The Chrome loopback test in `tests/browser.mjs` passed against both debug and release executables with two 100 MB files. It checked QR fragment handling, pairing, offer rejection, range responses, mismatch detection, verification and disconnect. The test pins a disposable certificate in Chrome.
- Offer snapshots now use OS cleanup. The Windows test checks four concurrent byte ranges and checks for leaked snapshots after both forced restarts. A failed checkpoint creation leaves no partial file. Older untracked temporary files cannot safely be identified by name alone.

## Open limits

No physical device pair, real QR scan, Safari connection, Android 17 runtime permission, WAN-disconnected LAN or performance result has passed yet. The emulator trial used a PC. The Android activity hosts one session with one offer and one upload up to 1 GiB each. Receipt checks require the original file, the host’s saved copy and the sidecar within 24 hours. Copies already exported from private Android storage need manual verification. History, multi-file offers and a signed Windows installer remain pending.

Read [AGENTS.md](AGENTS.md) and [ARCHITECTURE.md](ARCHITECTURE.md) before continuing. Check `git status -sb` and `git log -3 --oneline`.
