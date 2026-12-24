//! `kit` command-line entry point.

use clap::Parser;
use kit::cli::Cli;
use std::io::Write;

fn main() {
    let cli = Cli::parse();
    let json = cli.json;
    let verbose = cli.verbose;
    let exit = match kit::commands::run(cli) {
        Ok(()) => 0,
        Err(err) => {
            if json {
                let obj = serde_json::json!({
                    "ok": false,
                    "error": {
                        "kind": err.kind.code_name(),
                        "exit_code": err.exit_code(),
                        "message": err.message,
                        "changed": err.changed,
                        "hints": err.hints,
                        "detail": if verbose > 1 { err.detail.clone() } else { None },
                    }
                });
                // JSON errors go to stderr so stdout stays parseable, but a
                // consumer can also read the non-zero exit code.
                eprintln!(
                    "{}",
                    serde_json::to_string_pretty(&obj).unwrap_or_else(|_| "{}".into())
                );
            } else if err.kind == kit_core::error::ErrorKind::Cancelled {
                eprintln!("{}", err.render(verbose > 0));
            } else {
                eprint!("{}", err.render(verbose > 0));
            }
            err.exit_code()
        }
    };
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    std::process::exit(exit);
}
