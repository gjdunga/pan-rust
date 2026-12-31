//! Command handling for the `pan-rs` CLI. `run` is the test surface; `main` is
//! a small adapter around it.

use pan_core::{Headers, Numbers, Xref};

/// The output of one CLI run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: u8,
}

impl Output {
    fn ok(stdout: String) -> Self {
        Output {
            stdout,
            stderr: String::new(),
            exit_code: 0,
        }
    }

    fn error(stderr: String) -> Self {
        Output {
            stdout: String::new(),
            stderr,
            exit_code: 2,
        }
    }
}

/// The help text.
pub fn usage() -> String {
    format!(
        "pan-rs {}\n\
         \n\
         Usage:\n\
         \x20 pan-rs numbers <newsrc-ranges>   Normalize a newsrc range string, e.g. \"1-20,100\"\n\
         \x20 pan-rs xref <server> <header>     Parse an Xref header and list its targets\n\
         \x20 pan-rs --version                 Print the version\n\
         \x20 pan-rs --help                    Show this help\n",
        env!("CARGO_PKG_VERSION")
    )
}

/// Run one command. `args` does not include the program name.
pub fn run<I, S>(args: I) -> Output
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut args = args.into_iter().map(|s| s.as_ref().to_string());
    let Some(command) = args.next() else {
        return Output::ok(usage());
    };

    match command.as_str() {
        "-h" | "--help" | "help" => Output::ok(usage()),
        "-V" | "--version" | "version" => {
            Output::ok(format!("pan-rs {}\n", env!("CARGO_PKG_VERSION")))
        }
        "numbers" => {
            let Some(spec) = args.next() else {
                return Output::error(
                    "error: numbers needs a range string, e.g. \"1-20,100\"\n".to_string(),
                );
            };
            match spec.parse::<Numbers>() {
                Ok(numbers) => Output::ok(format!("{numbers}\n")),
                Err(err) => Output::error(format!("error: invalid range string: {err}\n")),
            }
        }
        "xref" => {
            let (Some(server), Some(header)) = (args.next(), args.next()) else {
                return Output::error("error: xref needs <server> and <header>\n".to_string());
            };
            let headers = match Headers::parse(&header) {
                Ok(headers) => headers,
                Err(err) => return Output::error(format!("error: invalid header line: {err}\n")),
            };
            let Some(value) = headers.get("Xref") else {
                return Output::error("error: header line has no Xref field\n".to_string());
            };
            let mut xref = Xref::new();
            xref.insert_header_value(&server, value);
            let mut stdout = String::new();
            for target in xref.iter() {
                stdout.push_str(&format!(
                    "{} {}:{}\n",
                    target.server, target.group, target.number
                ));
            }
            Output::ok(stdout)
        }
        other => Output::error(format!("error: unknown command '{other}'\n\n{}", usage())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_and_version() {
        for args in [vec![], vec!["--help"], vec!["-h"], vec!["help"]] {
            let out = run(args);
            assert_eq!(out.exit_code, 0);
            assert!(out.stdout.contains("Usage:"));
            assert!(out.stderr.is_empty());
        }

        for args in [vec!["--version"], vec!["-V"], vec!["version"]] {
            let out = run(args);
            assert_eq!(out.exit_code, 0);
            assert_eq!(
                out.stdout,
                format!("pan-rs {}\n", env!("CARGO_PKG_VERSION"))
            );
            assert!(out.stderr.is_empty());
        }
    }

    #[test]
    fn numbers_normalizes_range_string() {
        let out = run(["numbers", "1-75, 100-120, 150-200"]);
        assert_eq!(out.exit_code, 0);
        assert_eq!(out.stdout, "1-75,100-120,150-200\n");
        assert!(out.stderr.is_empty());
    }

    #[test]
    fn numbers_rejects_bad_range_string() {
        for spec in ["1,,2", "abc", "18446744073709551616"] {
            let out = run(["numbers", spec]);
            assert_eq!(out.exit_code, 2);
            assert!(out.stdout.is_empty());
            assert!(out.stderr.contains("invalid range string"));
        }
    }

    #[test]
    fn xref_parses_full_header_line() {
        let out = run([
            "xref",
            "srv",
            "Xref: news.example.org comp.lang.rust:1234 alt.test:42",
        ]);
        assert_eq!(out.exit_code, 0);
        assert_eq!(out.stdout, "srv alt.test:42\nsrv comp.lang.rust:1234\n");
        assert!(out.stderr.is_empty());
    }

    #[test]
    fn xref_skips_bad_tokens() {
        let out = run([
            "xref",
            "srv",
            "Xref: news.example.org bogus alt.test:42 bad..group:9 alt.bad:12x",
        ]);
        assert_eq!(out.exit_code, 0);
        assert_eq!(out.stdout, "srv alt.test:42\n");
    }

    #[test]
    fn xref_rejects_bad_header_line() {
        for header in ["not a header line", "Subject: no xref here"] {
            let out = run(["xref", "srv", header]);
            assert_eq!(out.exit_code, 2);
            assert!(out.stdout.is_empty());
            assert!(!out.stderr.is_empty());
        }
    }

    #[test]
    fn missing_args_and_unknown_command() {
        let out = run(["numbers"]);
        assert_eq!(out.exit_code, 2);
        assert!(out.stderr.starts_with("error: numbers needs"));

        let out = run(["xref", "srv"]);
        assert_eq!(out.exit_code, 2);
        assert!(out.stderr.starts_with("error: xref needs"));

        let out = run(["bogus"]);
        assert_eq!(out.exit_code, 2);
        assert!(out.stderr.contains("unknown command 'bogus'"));
        assert!(out.stderr.contains("Usage:"));
    }
}
