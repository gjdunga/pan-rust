# Tokio tasks and cooperative cancellation

The core runs on the Tokio multi-thread runtime. Each server connection has its own task. Every Server has a Connection Limit (ADR 0015); a connection task takes a permit before it opens a connection and returns it when it closes. Tasks send updates over bounded channels, the GUI reads snapshots, one SQLite writer thread owns all writes, no lock is held across `.await`, and CPU-heavy decode work runs on the blocking pool.

Every long operation takes a cancellation token. Cancel or Stop from the GUI or the CLI triggers the token. The task closes its connection and channels at once, frees its snapshot state, and the SQLite writer finishes or rolls back the current transaction. No worker is left running after Stop.

## Considered Options

- **Cancel by dropping the UI**: fast to write, but tasks keep running and can keep writing to the cache.
- **Blocking threads without Tokio**: simple, but many connections need manual thread management and make cancellation less uniform.

## Consequences

All tasks must use `tokio::select!` or `CancellationToken` at every await point. The core library exposes the token handle so the CLI and GUI share one cancel path.
