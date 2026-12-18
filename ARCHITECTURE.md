# DropMesh architecture

DropMesh is at the repository setup stage. The product's purpose and first user workflow are still open. No application code, runtime, storage model, or deployment target has been selected.

## Design decisions

### 001. Keep architecture and handoff notes in the repository

**Accepted on 2026-12-19**

A new session needs to recover both the reasoning behind the design and the current state of the work. Chat history alone may be unavailable after a context reset.

[ARCHITECTURE.md](ARCHITECTURE.md) records decisions and their consequences. [HANDOFF.md](HANDOFF.md) describes where to resume. Keeping them separate lets us replace outdated progress notes without losing the reasoning behind earlier choices. Git keeps both documents alongside the code they describe.

The trade-off is that the documents can drift from the implementation. [AGENTS.md](AGENTS.md) makes reviewing them part of each milestone. If a decision changes, mark it as superseded and link to its replacement.

## First application decision

Define the first user workflow and its constraints before selecting a stack. Use that workflow to describe which components are needed, what data crosses their boundaries, and how failures should be handled.
