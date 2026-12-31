# PAR2 engine: `par2rs`

We need PAR2 verify, repair, and create in `pan-core` for downloaded files and
uploads. Under ADR 0005 we benchmarked pure-Rust PAR2 crates on a sample set and
picked the fastest correct one. We picked `par2rs` 0.4.1.

## Considered Options

- **`par2rs` 0.4.1**: pure Rust, sync API for create, verify, repair, and
  cancellation. Has `Par2Creator`, `Par2Repairer`, and `Par2Error::Cancelled`.
- **`oxipar-core` 0.2.5**: pure Rust, sync create/verify/repair, SIMD encoder,
  clean `Job` cancellation. Also correct, but slower on the full
  create/verify/repair sample.
- **`rust-par2` 0.2.0** and **`par2-rs` 0.15.7**: verify and repair only, no
  create API. `par2-rs` also needs a newer toolchain than this workspace.
- **`parmesan-par2` 0.6.0**: full-featured, but its high-level create API is
  async and needs a runtime for a core path that is synchronous elsewhere.
- **Write the engine in `pan-core`**: too much risk and work when a correct
  pure-Rust engine exists.

## Benchmark

Sample: one 8 MiB deterministic file, 10% redundancy, 3 runs per crate, release
build, Linux x86_64. Both crates were checked for byte-exact repair of damaged
data and a truncated file. `par2rs` also repaired a two-file set with one
damaged file and one truncated file.

| Crate | Create avg | Verify good avg | Repair avg | Total |
| --- | ---: | ---: | ---: | ---: |
| `oxipar-core` 0.2.5 | 0.095 s | 0.040 s | 0.058 s | 0.193 s |
| `par2rs` 0.4.1 | 0.120 s | 0.005 s | 0.032 s | 0.157 s |

`par2rs` had the lowest total time and the fastest verify and repair. Create is
slower than `oxipar-core`, but create is the less frequent upload path.

## Consequences

- `pan-core` wraps `par2rs` in `par2.rs` and maps its errors and cancellation
  flag into the core API.
- `auto_check` finds a `.par2` index in a directory, verifies it, and repairs
  when needed.
- The `par2rs` crate adds its transitive dependencies (including `rayon` and
  `tracing`) to the workspace build.
