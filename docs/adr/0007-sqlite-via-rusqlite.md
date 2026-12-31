# SQLite via rusqlite bundled

We store the cache in SQLite and use the `rusqlite` crate with the `bundled` feature. SQLite's C source is compiled into the app, so Linux and Windows need no SQLite DLL or system package. SQLite is the reference implementation, so speed and I/O do not drop. It is not pure Rust. We will look at a pure-Rust SQLite replacement in a later version; this is tracked in issue #1.

## Considered Options

- **MariaDB/PostgreSQL server**: adds a service to install and run, too heavy for a desktop newsreader.
- **Pure-Rust key-value store (for example redb)**: pure Rust, but not SQLite, and not compatible with SQLite tools.
- **Pure-Rust SQLite-compatible engine**: not mature enough to trust for the cache now.

## Consequences

The build needs a C compiler for the SQLite source. The Windows build uses the MSVC tools that Rust already needs.
