# DropMesh handoff

Updated 2026-12-21 | [Public repository](https://github.com/Touseef4002/DropMesh) | `main`

## Where to resume

The first host and browser prototype is ready for device testing. Follow [README.md](README.md) for build, certificate and trial instructions. The original `DropMesh-PRD.md` is local and untracked. See its sections 5 and 9 if available.

1. Run the ARM64 executable on an Android phone in an on-device terminal. Confirm it can listen on the selected private IP and write the test directory. Record Android version and terminal environment. There is no APK or app target SDK yet.
2. With Windows off and the router disconnected from the internet, open the trusted HTTPS page in iPad Safari. Transfer two different 100 MB files in opposite directions and compare the saved bytes. Repeat on an Android tablet. Record OS versions, trust setup and outcomes.
3. Repeat after an address change and with multicast blocked. Check that mismatched certificates fail safely. Run a separate Windows-to-iPad trial. Keep each untested case open.
4. If the terminal cannot run the executable independently, prioritize a thin Android host interface. After the device trial, implement durable checkpoints, restart reconciliation and non-seekable Android document access.

## Verified on Windows

- Built Windows debug and release executables and cross-compiled the Android ARM64 release executable with NDK r27c. Checked the Android ELF architecture. No Android device was connected.
- Three Rust tests passed for source snapshots, byte ranges, corruption and overwrite prevention. Formatting and Clippy checks passed.
- `node tests/browser.mjs` passed in Chrome on loopback. A 100 MB download and a different 100 MB upload matched their sources by independent SHA-256 comparison. The browser also detected a wrong saved copy and verified the correct copy with BLAKE3.
- The trial checked TLS rejection without trust, private endpoint access, invitation reuse, declined offers, partial and unsatisfiable ranges, disconnect and local browser requests. Inspected the interface at 390 and 1024 pixels.

## Remaining limits

The automated browser test pins a temporary certificate in Chrome. It cannot establish Safari trust, Android runtime behavior, offline LAN operation or performance. No physical device pair has passed yet. Record 12 transfer directions and 18 host/direction combinations for release.

The trial allows one offered file and one accepted upload up to 1 GiB each. Restart interrupted uploads. Persistent recovery, discovery, QR pairing, installed app shells, cleanup after forced termination, diagnostics and accessibility testing remain open.

Read [AGENTS.md](AGENTS.md) and [ARCHITECTURE.md](ARCHITECTURE.md) before continuing. Check `git status -sb` and `git log -3 --oneline`. Keep device credentials and private evidence out of Git.
