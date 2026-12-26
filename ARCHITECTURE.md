# DropMesh architecture

DropMesh is a local file transfer prototype for Windows, Android and iPad. The Windows desktop, command-line and native Android hosts share the same Rust engine. The browser client runs locally. Physical-device testing is pending.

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

The browser uses a worker and bundled WebAssembly to hash files in 4 MiB slices. A download is verified only when the user selects the saved copy and it matches. For uploads, the host approves the metadata first. It checks chunk offsets, lengths and hashes, rereads the staged file, then publishes it without overwriting the host-selected destination. Peer-supplied names never select a local path.

One chunk at a time keeps memory use predictable. Section 007 describes how an interrupted upload resumes.

### 006. Run the trial host inside an Android activity

**Implemented for the feasibility trial on 2026-12-21**

The command-line approach in decision 004 needs an on-device terminal. To let Android users host independently, the trial APK calls the shared Rust library through JNI. A single Java activity owns the system pickers, local network permission, QR display and approval dialogs. The console and activity both implement the same host callbacks. A native activity lets us test the Android file and network APIs before committing to the proposed Tauri interface. It adds a small platform-specific UI to maintain.

Android passes a borrowed document descriptor, which Rust duplicates and reads sequentially. The snapshot works with streams that cannot seek. The private destination survives an app restart after a completed upload. Android exports it through the document picker and compares SHA-256 digests of the private file and the provider's saved copy before clearing the private file. This extra read protects against an incomplete provider write. Failed exports leave the verified original available for retry.

The device owner supplies a password-protected PKCS#12 identity. Android checks the leaf validity period and exact IP address, then passes the leaf and key to rustls in memory. The browser validates trust separately. The invitation travels in a URL fragment that the browser clears on load. Sharing stops when the activity goes into the background. This avoids a background service during the trial and requires the user to keep the app open.

Each approval dialog owns its own response. Dismissing a pending dialog resolves it as declined so a waiting Rust thread cannot consume a decision from a later session. A certificate bundle must contain exactly one private-key entry to avoid selecting a different identity by accident.

### 007. Resume verified uploads at the chosen destination

The host keeps a SQLite sidecar beside each destination and a randomly named staging file in the same private directory. This lets the host publish a verified file without copying a second full payload out of SQLite. An exclusive database lock prevents two sessions from writing the same partial file. The database stores the random transfer ID, display name, size, BLAKE3 digest, expiry and verified chunk hashes. Invitations and session cookies stay in memory.

The host syncs each 4 MiB write before committing its offset and digest. A crash between those steps can cost one extra transmission. Reopening a matching offer requires host approval and a scan of the recorded bytes. This costs a local read but finds damaged chunks and avoids re-sending valid ones. A different name, size or file digest leaves the old job intact. The browser sends only the requested offsets, with the approved transfer ID. Repeated identical chunks are safe while a job is open. Conflicting bytes are rejected.

Final verification rereads the entire file before publishing without replacement. An interrupted final save can retry on the next matching offer, even if no chunks are missing. Cancellation and expiry remove the partial file and clear the database rows. The 24-hour window starts at creation and renews with each newly committed chunk. The host checks at startup, on transfer activity and once a minute while running. A stopped host can clean up only when that destination is opened again. Empty database files may remain.

### 008. Pause between acknowledged chunks

The worker waits for the browser page after each successful chunk. Pause and cancel let that chunk settle before stopping further requests, so the page can show the saved percentage and host-reported expiry. A final chunk that has already been published wins a race with cancellation. Resume rehashes the selected file and requests host approval again. This adds a local read and a prompt, but uses the same recovery path after a browser reload, network loss or host restart.

The browser computes progress from the missing byte count. Speed and ETA use only bytes acknowledged during this attempt. Cancellation requires the approved transfer ID. If a different file was selected after reconnecting, clearing the older checkpoint requires explicit host approval. Downloads remain browser-managed.

### 009. Confirm a completed upload when the final response is lost

A dropped HTTPS response can leave the sender uncertain even though the host has already saved the file. A second upload could create a duplicate. An existing path alone also gives no evidence that DropMesh saved it. The host therefore keeps one completion receipt per destination in the checkpoint database for 24 hours. It contains the random transfer ID, a hash of the display name, byte count, BLAKE3 digest and expiry. This short-lived record supports retries. It does not provide a transfer history.

The host verifies the staged file and commits the receipt before publishing without replacement. Checking the receipt requires an absent staging path and a regular destination file. If the host stops before publication, ordinary checkpoint recovery can still finish the save. If it stops after publication, the next approved check can reconcile the receipt and clear leftover checkpoint rows. A failed publish invalidates the receipt. Expiry never deletes a completed file.

A sender can repeat the offer after pairing. The host asks separately for permission to confirm an existing file, checks the offer against the receipt and rereads the saved bytes. A match returns HTTP 200 without a new upload or another save event. A mismatch leaves the destination untouched. This costs a local read on each retry. Android can reopen a session for confirmation while the verified private file is pending export. Export and discard remain unavailable while sharing. Once the private file is gone, DropMesh cannot verify a copy in an external document provider through this route.

### 010. Give offer snapshots and upload checkpoints different lifetimes

An offered file is needed only while the host is running. An ordinary named temporary file can survive forced process termination because its destructor never runs. DropMesh now opens an anonymous temporary file in the private working directory. Android unlinks the name immediately and Windows requests deletion on final handle close. The OS can therefore reclaim the snapshot after a crash without a directory sweep that could delete another session’s files.

Download requests share the snapshot handle. Each reads at an explicit offset in blocks of up to 256 KiB, so simultaneous range requests cannot move one another’s cursor. A slow client requests more data only as its response drains. The server propagates read failures and unexpected EOF.

An interrupted upload still needs a named file to resume. The host commits its random staging ID to SQLite before creating the partial file. A failed database insert leaves no file. A failed file creation rolls back the job entry. An interrupted setup with a missing file follows the existing empty checkpoint recovery path.

### 011. Check the Android document stream before inviting a peer

Android document providers can supply a pipe with no length or seek support. Reading the raw data descriptor alone can turn a failed producer into an apparently valid short file. The activity now keeps the provider’s ParcelFileDescriptor and optional declared size. Rust duplicates the data descriptor and reads it sequentially into the private snapshot. Before starting HTTPS it calls back into Java to check the pipe’s error channel and compare the observed count with any declared length. A provider failure stops the session and asks the owner to select a local copy.

Known sizes allow an early free-space check. The streaming limit still applies if the provider omits or understates the length. Treating every unknown size as an error would exclude valid streams. If a provider silently truncates a stream and supplies neither a length nor an error, the receiver can verify only the bytes the provider returned.

### 012. Run the Windows host in a child process

The Windows desktop app starts one copy of the Rust executable per session with redirected standard input and output. A Windows-only `--desktop` mode emits line-oriented events for the invitation, QR modules, approval requests, connection, verified upload bytes, cancellation and final save or receipt confirmation. Only the private input pipe carries decisions. Closing it shuts down the listener even if the window exits unexpectedly. A new process gets a fresh invitation and fresh pipes. Normal terminal prompts and the Android interface remain available.

The existing Rust library also builds as a DLL. Calling it from a managed window would require a native interface for callback ownership, strings and cancellation across runtimes. Separate processes give a simpler lifetime boundary at the cost of a companion executable. The host generates the QR locally using Project Nayuki’s QR Code generator. The invitation is never a command-line argument. The desktop does not run a second HTTP listener.

### 013. Use a native Windows host window for the desktop trial

The proposed Tauri shell in decision 002 would add a webview build and a second frontend application to this trial. The x64 Windows build uses WPF and the .NET Framework compiler already available on the development PC. It embeds XAML in the launcher and uses native file pickers, keyboard controls and a drop target. This keeps the existing Rust host and browser protocol intact. The trade-off is a Windows-specific UI and a two-executable package. Installed peer discovery and joining remain separate work.

The launcher starts the companion executable from its own directory, uses a private IPv4 address and lets the OS assign an available port. Paths go directly to the child without shell evaluation. The window never reads the private key contents. QR and manual invitations disappear on the first approval request. A one-use invitation lasts at most two minutes. Approvals default to the decline control. Closing the window closes the host input pipe. Verified progress comes from stored chunk lengths, including resumed and out-of-order chunks. Open location selects the saved path in Explorer without opening the received file.

### 014. Advertise only during pairing

Installed clients need a nearby list on an offline LAN. The shared Rust host advertises `_dropmesh._tcp.local.` on the selected IPv4 interface using DNS-SD over mDNS. Each invitation gets a fresh random instance and hostname. The only application TXT field is `v=1`. The address, port and presence are visible on the LAN. The invitation, certificate fingerprint, user identity and filenames stay out of discovery.

A persistent device name would allow tracking across sessions. A directory service would need infrastructure. Local multicast instead depends on the router and OS. Android holds a Wi-Fi multicast lock while displaying the invitation. The host withdraws on the first valid pairing attempt, the last invalid attempt, timeout or shutdown. A 15-second TTL limits stale records after a crash. Manual entry remains available if multicast fails.

The three-second browser returns at most 32 distinct endpoints. It filters incompatible versions, unusable ports, the local LAN address and non-private addresses. Loopback is for same-machine testing only. These hints are untrusted. Selecting one must still authenticate the HTTPS host and pass the existing invitation and approval checks.

### 015. Confirm the host before sending the invitation

The installed client treats a typed endpoint and a discovered endpoint alike. A probe records the leaf certificate and rejects the handshake. Both devices display the first 96 bits of the BLAKE3 hash of the DER certificate in six groups. After the user compares every group and approves, a fresh rustls connection accepts only the identical full leaf and verifies the handshake signature. A certificate change fails closed. The extra handshake avoids holding a TLS negotiation open while a person compares the screens. This is explicit per-session trust, independent of system roots, expiry and hostname checks. A user who skips the comparison can authorize an impostor. Browser trust requirements are unchanged.

The invitation travels through the companion’s input pipe and then over that single authenticated connection. The client follows no redirects, keeps the cookie in memory and uses the existing six-digit host approval. A session transfers one file in either direction. Native downloads use authenticated GET requests on the chunk route with a BLAKE3 digest on each response. This lets the receiver reuse the same checkpoint, whole-file verification and no-overwrite path as browser uploads. The receiver chooses the local path and approves the manifest before requesting any file bytes. A sender accepts only ordered, aligned offsets within the snapshot. Interrupted sessions require fresh pairing.

### 016. Choose one transfer direction before joining

The Windows setup window shares file pickers, approval controls and progress reporting between hosting, joining to send and joining to receive. Choosing a direction up front keeps the source and destination explicit. Receiving requires no outgoing file. The editable address list supports manual entry even when search fails. A short-lived companion process browses the selected interface so the window stays responsive and the invitation stays out of command-line arguments.

### 017. Use the same native transfer path on Android

The activity offers host, send and receive modes. The existing document picker supplies send snapshots, including reliable pipe error and size checks. Native receives use the same private destination and verified export as browser uploads. This preserves recovery after interruption and avoids exposing partially written files to a document provider. It also means only one incoming job or unexported save can occupy the inbox at a time.

The foreground activity owns a single cancellable Rust session. Leaving the activity dismisses pending approval and signals the runtime to stop. A separate three-second search runs off the UI thread and releases the Wi-Fi multicast lock on completion or backgrounding. Both search and manual joining use the same local-network permission gate. A background service would require a separate permission, notification and lifecycle design.
