# Established Rust crates, chosen for speed

We build the port from established Rust crates, but only when they do not cost speed or I/O. Before a crate is adopted, we check that it does the job at the same speed as the rest of the pipeline. A crate that is written in pure Rust is preferred. A crate that uses C or platform code needs a clear reason, such as a missing mature pure-Rust option or access to an operating system feature.

## Considered Options

- **Write every layer ourselves**: full control, but a large amount of slow and risky work for TLS, SQLite, GUI, and decoding.
- **Use any established crate without a speed check**: faster to start, but can hide slow I/O or extra copies in the hot path.

## Consequences

The main crates (Tokio, rustls, eframe/egui, serde/toml) are pure Rust. Each new crate is checked with a benchmark or a test before it enters the hot path. Where no suitable pure-Rust crate exists, we record the reason in an ADR.
