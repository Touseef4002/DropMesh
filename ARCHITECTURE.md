# DropMesh architecture

DropMesh is a proposed local file transfer tool for Windows, Android phones and tablets, and iPad. The design below is based on the 19 December 2026 product proposal. No application code or device test results exist yet.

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
