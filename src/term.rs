//! Terminal presentation helpers shared by the CLI.

use kit_core::error::{KitError, Result};
use std::io::{IsTerminal, Write};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum ColorChoice {
    Auto,
    Always,
    Never,
}

#[derive(Debug, Clone)]
pub struct Ui {
    pub json: bool,
    pub color: bool,
    pub quiet: bool,
    pub verbose: u8,
    /// When set, output is appended here instead of being written to the
    /// terminal. Used by the TUI and tests so operations can be reused
    /// without their human output corrupting the screen.
    pub captured: Option<Arc<Mutex<Vec<String>>>>,
}

impl Ui {
    pub fn new(json: bool, color: ColorChoice, quiet: bool, verbose: u8) -> Self {
        let color = match color {
            ColorChoice::Always => true,
            ColorChoice::Never => false,
            ColorChoice::Auto => {
                std::io::stdout().is_terminal()
                    && std::env::var_os("NO_COLOR").is_none()
                    && std::env::var("TERM").map(|t| t != "dumb").unwrap_or(true)
            }
        };
        Ui {
            json,
            color,
            quiet,
            verbose,
            captured: None,
        }
    }

    /// Create a UI whose output is collected in memory.
    pub fn capturing(color: bool) -> (Ui, Arc<Mutex<Vec<String>>>) {
        let buf = Arc::new(Mutex::new(Vec::new()));
        (
            Ui {
                json: false,
                color,
                quiet: false,
                verbose: 0,
                captured: Some(buf.clone()),
            },
            buf,
        )
    }

    fn capture_push(&self, text: &str) -> bool {
        if let Some(buf) = &self.captured {
            if let Ok(mut guard) = buf.lock() {
                guard.push(text.to_string());
            }
            true
        } else {
            false
        }
    }

    /// Apply a basic ANSI SGR code when color is enabled.
    pub fn paint(&self, code: &str, text: &str) -> String {
        if self.color && !text.is_empty() {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_string()
        }
    }

    pub fn bold(&self, s: &str) -> String {
        self.paint("1", s)
    }
    pub fn dim(&self, s: &str) -> String {
        self.paint("2", s)
    }
    pub fn green(&self, s: &str) -> String {
        self.paint("32", s)
    }
    pub fn red(&self, s: &str) -> String {
        self.paint("31", s)
    }
    pub fn yellow(&self, s: &str) -> String {
        self.paint("33", s)
    }
    pub fn cyan(&self, s: &str) -> String {
        self.paint("36", s)
    }
    pub fn sky(&self, s: &str) -> String {
        self.paint("38;5;117", s)
    }

    /// Print a normal status line (suppressed by --quiet, never in --json).
    pub fn say(&self, msg: &str) {
        if self.captured.is_some() {
            self.capture_push(msg);
        } else if !self.quiet && !self.json {
            println!("{msg}");
        }
    }

    /// Write preformatted text (such as a diff patch), honoring capture,
    /// quiet and JSON modes. No newline is added.
    pub fn patch(&self, text: &str) {
        if self.captured.is_some() {
            let _ = self.capture_push(text);
        } else if !self.quiet && !self.json {
            print!("{text}");
            let _ = std::io::stdout().flush();
        }
    }

    /// Print a note to stderr (suppressed by --quiet).
    pub fn note(&self, msg: &str) {
        if self.captured.is_some() {
            self.capture_push(msg);
        } else if !self.quiet {
            eprintln!("{msg}");
        }
    }

    /// Print debug detail to stderr when -v is given.
    pub fn debug(&self, msg: &str) {
        if self.captured.is_some() {
            if self.verbose > 0 {
                self.capture_push(&format!("debug: {msg}"));
            }
        } else if self.verbose > 0 {
            eprintln!("{}", self.dim(&format!("debug: {msg}")));
        }
    }

    /// Print structured JSON to stdout.
    pub fn print_json<T: serde::Serialize>(&self, value: &T) -> Result<()> {
        let text = serde_json::to_string_pretty(value)
            .map_err(|e| KitError::generic(format!("Could not encode JSON output: {e}")))?;
        if self.captured.is_some() {
            self.capture_push(&text);
        } else {
            println!("{text}");
        }
        Ok(())
    }
}

/// Flush stdout, ignoring broken pipe in a friendly way.
pub fn flush_stdout() {
    let _ = std::io::stdout().flush();
}
