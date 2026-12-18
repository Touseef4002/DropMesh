# DropMesh handoff

Updated 2026-12-19 | [Public repository](https://github.com/Touseef4002/DropMesh) | `main`

## Where to resume

The initial requirements review is complete. The local `DropMesh-PRD.md` remains untracked and will be absent from a fresh clone. The next proposed milestone is the trusted HTTPS feasibility test in sections 5 and 9. Record the OS versions, Android target SDK, and how the iPad resolves and trusts each host before testing.

1. With Windows off and the router disconnected from the internet, serve the client from an Android phone. Check that Safari validates the certificate and loads without external requests.
2. Transfer a 100 MB file in each direction. Compare each saved file's digest with its source. Repeat with the Android tablet and after a host address change.
3. Check HTTPS on Windows separately. Record trust setup, device results, and failures before marking iPad support complete.

## Open questions from the review

- Can Safari reach a certificate-valid address when multicast is blocked? Test this separately from an address change. Check Android local network permission denial and recovery for both hosting and joining.
- How will each advertised digest and range response stay tied to one file version if the source changes during transfer? Include non-seekable Android sources.
- How will a restarted receiver recognize a completed export if it crashed before recording the receipt? Test that retrying cannot silently create a second copy.
- The 12 directions cover 18 cases when both possible hosts are exercised for installed pairs. Decide how to record host coverage and add explicit checks for cancellation, cleanup, diagnostic privacy, and accessibility.

## Current state

- The repository contains project documentation only. No implementation is in progress.
- [ARCHITECTURE.md](ARCHITECTURE.md) distinguishes the accepted documentation workflow from proposed application decisions.
- GitHub visibility, the `origin` remote, the initial push, and local Markdown links were verified. There are no build or test commands yet.
- The main open question is whether Safari can establish trust reliably on the target network. No device tests have run.

## Continuing the work

Read [AGENTS.md](AGENTS.md) for the milestone and documentation workflow. Run `git status -sb` and `git log -3 --oneline` to check the working tree and recent history before editing. Update this file with the latest verified state and next step when handing off.
