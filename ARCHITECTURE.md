# DropMesh architecture

DropMesh is a local file transfer prototype for Windows, Android and iPad. The command-line host and browser client work together on Windows loopback. The application shells and physical-device matrix are still pending.

## Design decisions

### 001. Keep architecture and handoff notes in the repository

**Accepted on 2026-12-19**

A new session needs to recover both the reasoning behind the design and the current state of the work. Chat history alone may be unavailable after a context reset.

[ARCHITECTURE.md](ARCHITECTURE.md) records decisions and their consequences. [HANDOFF.md](HANDOFF.md) describes where to resume. Keeping them separate lets us replace outdated progress notes without losing the reasoning behind earlier choices. Git keeps both documents alongside the code they describe.

The trade-off is that the documents can drift from the implementation. [AGENTS.md](AGENTS.md) makes reviewing them part of each milestone. If a decision changes, mark it as superseded and link to its replacement.

### 002. Connect two devices directly over HTTPS

**Proposed, pending device tests**

Transfers must work with the internet disconnected and, for mobile pairs, with Windows switched off. A Windows or Android app hosts the session on the local network. Either participant can offer files, so the receiver can host too. This removes the need for a relay or an always-on PC.

The proposed Windows and Android apps use Tauri 2 and share a Rust transfer engine. The engine handles HTTPS, streaming, verification, and recovery. Platform code handles file access and device lifecycle. Sharing the engine keeps transfer behavior consistent while preserving each platform's storage rules.

HTTPS lets installed apps and Safari use the same protocol. A second transport such as QUIC would add another implementation to test before a performance baseline exists.

### 003. Serve the iPad client from the session host

**Proposed, pending Safari trust and file transfer tests**

The host serves all web assets locally. Safari can join and send or receive files without a native iPad build, but the iPad cannot host a session. A QR invitation identifies the session. Safari must separately trust the certificate for the host address.

If trust fails, pairing must stop. Test offline transfers in both directions and repeat after an address change. If certificate setup proves impractical, evaluate the build and signing requirements for a native iPad client.

### 004. Test the host and browser before building the installed interfaces

**Implemented for the feasibility trial on 2026-12-21**

The same Rust program builds for Windows and Android ARM64. Axum serves both the API and embedded browser assets over rustls. A command-line host keeps certificate and transfer tests independent of Tauri packaging. It requires a terminal and readable file paths, so the trial cannot establish Android app permissions or document-provider support.

The host binds to one private or loopback IPv4 address. The device owner supplies a matching certificate and key. One 128-bit invitation expires after two minutes or five incorrect guesses. A matching invitation consumes it, and the host confirms the browser's displayed code. A secure HTTP-only cookie identifies the approved session. The server checks the origin of state changes. Disconnect closes the session and stops the listener.

### 005. Keep the offered bytes stable and verify before saving

**Implemented for the feasibility trial on 2026-12-21**

The host copies one file to a private working directory before advertising its BLAKE3 digest. Later edits to the original cannot mix versions across HTTP range requests. The digest also serves as the strong ETag. This costs an extra local copy and limits the prototype to 1 GiB per file.

The browser uses a worker and bundled WebAssembly to hash files in 4 MiB slices. A download is verified only when the user selects the saved copy and it matches. For uploads, the host approves the metadata first. It checks sequential chunk hashes, rereads the staged file, then publishes it without overwriting the host-selected destination. Peer-supplied names never select a local path.

One chunk at a time keeps memory use predictable. A failed upload restarts from zero. Durable checkpoints and reconciliation after a process crash require a later storage milestone.
