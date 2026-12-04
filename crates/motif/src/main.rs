//! The motif command.

mod browse;
mod catalog;
mod import;
mod locate;
mod preview;
mod registry;
mod wallpapers;

use std::error::Error;
use std::fmt;
use std::io::{self, Write};
use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// Import, browse and preview desktop color themes.
#[derive(Debug, Parser)]
#[command(name = "motif", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    Import(import::Args),
    Catalog(catalog::Args),
    Wallpapers(wallpapers::Args),
    Preview(preview::Args),
    Browse(browse::Args),
    Registry(registry::Args),
}

fn main() -> ExitCode {
    // Usage errors, --help and --version exit here, with status 2 or 0.
    let cli = Cli::parse();
    let result: Result<(), Box<dyn Error>> = match cli.command {
        Command::Import(args) => import::run(&args).map_err(Into::into),
        Command::Catalog(args) => catalog::run(&args).map_err(Into::into),
        Command::Wallpapers(args) => wallpapers::run(&args).map_err(Into::into),
        Command::Preview(args) => preview::run(&args).map_err(Into::into),
        Command::Browse(args) => browse::run(&args).map_err(Into::into),
        Command::Registry(args) => registry::run(&args).map_err(Into::into),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            error(err.as_ref());
            ExitCode::FAILURE
        }
    }
}

/// Prints an error and its chain of causes on one line.
fn error(err: &dyn Error) {
    diagnostic(&format!("motif: {}", describe(err)));
}

/// Returns an error and its chain of causes on one line.
fn describe(err: &dyn Error) -> String {
    let mut line = err.to_string();
    let mut source = err.source();
    while let Some(cause) = source {
        line.push_str(": ");
        line.push_str(&cause.to_string());
        source = cause.source();
    }
    line
}

/// Prints a warning.
fn warning(message: &dyn fmt::Display) {
    diagnostic(&format!("motif: warning: {message}"));
}

/// Writes a line to standard error. A failure to do so cannot be reported
/// anywhere, so it is ignored.
fn diagnostic(line: &str) {
    let _ = writeln!(io::stderr().lock(), "{line}");
}
