# DropMesh handoff

Updated 2026-12-23 | [Public repository](https://github.com/Touseef4002/DropMesh) | `main`

## Where to resume

The shared host and browser worker now support resumable uploads. Next add pause, resume, cancellation, speed and ETA to the browser. Interrupt a 100 MB upload after ten acknowledged chunks, restart the host with the same destination, pair again and measure how many bytes are sent. Rebuild both platforms after the UI changes.

Build and run the Android host using [README.md](README.md). The local test APK is `target/android/DropMesh-debug.apk`. Keep signing material and device credentials out of Git. The original `DropMesh-PRD.md` is local and untracked. Its sections 5 and 9 define the first feasibility trial.

1. Install on the Android phone and tablet. Record the OS, network permission outcome, local address, certificate format and Safari trust setup. Test permission denial and recovery on Android 17.
2. With the router offline and Windows off, run a 100 MB transfer in both directions between each Android host and iPad Safari. Scan the QR code, check the six digits, use local storage and compare saved copies. Test manual entry separately.
3. Retest after an address change, certificate mismatch and multicast suppression. Record Windows hosting separately. The full release matrix covers 12 directions and 18 combinations of host and direction.
4. Next engineering work includes cleanup of abandoned staging files and testing non-seekable document providers. Preserve verified private files until export succeeds or the owner explicitly discards them.

## Verified on the development machine

- The Android trial APK targets SDK 37 with minimum 26. It contains ARM64 and x86-64 libraries built with NDK r27c. APK signature and 16 KiB ZIP alignment checks passed.
- On an Android 11 x86-64 emulator, selected a certificate and local document with the Android picker. The default OpenSSL 3 bundle failed to import. A disposable compatibility bundle worked. The app displayed an invitation and accepted the matching code through a native dialog.
- A Windows HTTPS test client used an ADB connection to the emulator. The host served 100,000,000 bytes that matched the original and accepted a different 100,000,000-byte upload after approval. Forced app restart after disconnect preserved the verified upload. Export to Downloads passed readback and an independent SHA-256 comparison.
- Sending the activity to the background during a pairing dialog rejected the pending request. A new session then passed the two 100 MB transfers again. Cancelling the save picker retained the verified copy. Retrying with an existing name created a numbered copy in Downloads, and both saved files matched the upload.
- On Windows, six Rust tests covering checkpoint recovery, expiry, cancellation and file integrity and Clippy passed. `node tests/browser.mjs` passed in Chrome on loopback with two 100 MB files. It checked QR fragment handling, pairing, offer rejection, range responses, mismatch detection, verification and disconnect. The test pins a disposable certificate in Chrome.

## Open limits

No physical device pair, real QR scan, Safari connection, Android 17 runtime permission, WAN-disconnected LAN or performance result has passed yet. The emulator trial used a PC. The Android activity hosts one session with one offer and one upload up to 1 GiB each. The installed peer client, Windows GUI and discovery are pending.

Read [AGENTS.md](AGENTS.md) and [ARCHITECTURE.md](ARCHITECTURE.md) before continuing. Check `git status -sb` and `git log -3 --oneline`.
