mod analysis;
mod ast_clone;
mod check;
mod clone;
mod config;
mod context;
mod corpus;
mod deps;
mod diagnostic;
mod lang;
mod metrics;
mod rule;
mod rust_modules;
mod source;
mod syntax;
mod text;
mod token;

use std::env;
use std::fmt;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use check::CheckError;
use corpus::CorpusError;

fn main() -> ExitCode {
    match run(env::args().skip(1)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: impl Iterator<Item = String>) -> Result<(), AppError> {
    let mut args = args;
    let Some(command) = args.next() else {
        return Err(AppError::Usage(
            "expected command `check` or `calibrate`; usage: code-std check <path>... [--format json] or code-std calibrate <corpus> [--format json] [--gate]"
                .to_owned(),
        ));
    };
    match command.as_str() {
        "check" => run_check(args),
        "calibrate" => run_calibrate(args),
        _ => Err(AppError::Usage(format!(
            "unknown command `{command}`; expected `check` or `calibrate`"
        ))),
    }
}

fn run_check(args: impl Iterator<Item = String>) -> Result<(), AppError> {
    let mut paths = Vec::new();
    let mut config = None;
    let mut args = args;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--format" => {
                let Some(value) = args.next() else {
                    return Err(AppError::Usage(
                        "option `--format` requires a value; expected `json`".to_owned(),
                    ));
                };
                require_json_format(&value)?;
            }
            "--config" => {
                let Some(value) = args.next() else {
                    return Err(AppError::Usage(
                        "option `--config` requires a path".to_owned(),
                    ));
                };
                config = Some(PathBuf::from(value));
            }
            value if value.starts_with('-') => {
                return Err(AppError::Usage(format!("unknown option `{value}`")));
            }
            value => paths.push(PathBuf::from(value)),
        }
    }
    if paths.is_empty() {
        return Err(AppError::Usage(
            "expected at least one path; usage: code-std check <path>... [--format json] [--config path]"
                .to_owned(),
        ));
    }

    let report = check::run(&paths, config.as_deref())?;
    write_json(&report)
}

fn run_calibrate(args: impl Iterator<Item = String>) -> Result<(), AppError> {
    let mut paths = Vec::new();
    let mut gate = false;
    let mut args = args;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--format" => {
                let Some(value) = args.next() else {
                    return Err(AppError::Usage(
                        "option `--format` requires a value; expected `json`".to_owned(),
                    ));
                };
                require_json_format(&value)?;
            }
            "--gate" => gate = true,
            value if value.starts_with('-') => {
                return Err(AppError::Usage(format!("unknown option `{value}`")));
            }
            value => paths.push(PathBuf::from(value)),
        }
    }
    if paths.len() != 1 {
        return Err(AppError::Usage(
            "expected exactly one corpus path; usage: code-std calibrate <corpus> [--format json] [--gate]"
                .to_owned(),
        ));
    }

    let report = corpus::calibrate(&paths[0])?;
    write_json(&report)?;
    if gate && let Some(message) = report.gate_failure() {
        return Err(AppError::Gate(message));
    }
    Ok(())
}

fn require_json_format(value: &str) -> Result<(), AppError> {
    if value == "json" {
        Ok(())
    } else {
        Err(AppError::Usage(format!(
            "unsupported format `{value}`; expected `json`"
        )))
    }
}

fn write_json<T: serde::Serialize>(report: &T) -> Result<(), AppError> {
    let json = serde_json::to_string_pretty(report)
        .map_err(|error| AppError::Output(error.to_string()))?;
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "{json}").map_err(|source| AppError::Output(source.to_string()))?;
    Ok(())
}

#[derive(Debug)]
enum AppError {
    Usage(String),
    Check(CheckError),
    Corpus(CorpusError),
    Gate(String),
    Output(String),
}

impl fmt::Display for AppError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(message) => formatter.write_str(message),
            Self::Check(error) => error.fmt(formatter),
            Self::Corpus(error) => error.fmt(formatter),
            Self::Gate(message) => formatter.write_str(message),
            Self::Output(message) => write!(formatter, "cannot write report: {message}"),
        }
    }
}

impl std::error::Error for AppError {}

impl From<CheckError> for AppError {
    fn from(error: CheckError) -> Self {
        Self::Check(error)
    }
}

impl From<CorpusError> for AppError {
    fn from(error: CorpusError) -> Self {
        Self::Corpus(error)
    }
}
