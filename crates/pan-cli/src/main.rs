//! Thin adapter for the `pan-rs` CLI. Command handling lives in the library.

use std::process::ExitCode;

fn main() -> ExitCode {
    let output = pan_cli::run(std::env::args().skip(1));
    if !output.stdout.is_empty() {
        print!("{}", output.stdout);
    }
    if !output.stderr.is_empty() {
        eprint!("{}", output.stderr);
    }
    ExitCode::from(output.exit_code)
}
