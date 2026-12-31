# TOML config and SQLite cache

We decided that the Rust Pan stores settings in TOML and its article and group cache in SQLite. It does not read or write Pan's profile folder as its live data store.

## Considered Options

- **Reuse Pan's `~/.pan2` formats**: lets both apps share one profile, but locks us to old file layouts and Unix-style paths on Windows.

## Consequences

On first run the app offers a one-time import of a Pan `~/.pan2` profile: servers (no passwords), subscriptions, newsrc read state, scores, and safe preferences such as window layout. The old files stay unchanged.
