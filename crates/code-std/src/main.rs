mod analysis;
mod baseline;
mod check;
mod clone;
mod config;
mod context;
mod corpus;
mod deps;
mod diagnostic;
mod diff;
mod fingerprint;
mod lang;
mod metrics;
mod render;
mod rule;
mod rust_attributes;
mod rust_modules;
mod source;
mod syntax;
mod text;
mod token;

use std::env;
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use baseline::BaselineError;
use check::CheckError;
use corpus::CorpusError;
use diff::DiffError;
use render::OutputFormat;

pub(crate) const BIN: &str = env!("CARGO_BIN_NAME");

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
        return Err(AppError::Usage(format!(
            "expected command `check`, `baseline` or `calibrate`; usage: {BIN} check <path>... [--format json|sarif|text] [--config <path>] [--baseline <path>] [--diff <path|->] | {BIN} baseline <path>... --output <path> [--config <path>] | {BIN} calibrate <corpus> [--format json] [--gate]"
        )));
    };
    match command.as_str() {
        "check" => run_check(args),
        "baseline" => run_baseline(args),
        "calibrate" => run_calibrate(args),
        _ => Err(AppError::Usage(format!(
            "unknown command `{command}`; expected `check`, `baseline` or `calibrate`"
        ))),
    }
}

fn run_check(args: impl Iterator<Item = String>) -> Result<(), AppError> {
    let mut paths = Vec::new();
    let mut config = None;
    let mut baseline_path = None;
    let mut diff_path = None;
    let mut format = OutputFormat::Text;
    let mut args = args;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--format" => {
                let Some(value) = args.next() else {
                    return Err(AppError::Usage(
                        "option `--format` requires a value; expected `json`, `sarif` or `text`"
                            .to_owned(),
                    ));
                };
                format = OutputFormat::parse(&value).ok_or_else(|| {
                    AppError::Usage(format!(
                        "unsupported format `{value}`; expected `json`, `sarif` or `text`"
                    ))
                })?;
            }
            "--config" => {
                let Some(value) = args.next() else {
                    return Err(AppError::Usage(
                        "option `--config` requires a path".to_owned(),
                    ));
                };
                config = Some(PathBuf::from(value));
            }
            "--baseline" => {
                let Some(value) = args.next() else {
                    return Err(AppError::Usage(
                        "option `--baseline` requires a path".to_owned(),
                    ));
                };
                baseline_path = Some(PathBuf::from(value));
            }
            "--diff" => {
                let Some(value) = args.next() else {
                    return Err(AppError::Usage(
                        "option `--diff` requires a path or `-`".to_owned(),
                    ));
                };
                diff_path = Some(value);
            }
            value if value.starts_with('-') => {
                return Err(AppError::Usage(format!("unknown option `{value}`")));
            }
            value => paths.push(PathBuf::from(value)),
        }
    }
    if paths.is_empty() {
        return Err(AppError::Usage(format!(
            "expected at least one path; usage: {BIN} check <path>... [--format json|sarif|text] [--config path] [--baseline path] [--diff path|-]"
        )));
    }

    let mut report = check::run(&paths, config.as_deref())?;
    if let Some(diff_path) = diff_path {
        let changes = diff::load(&diff_path)?;
        report.retain_findings(|finding| changes.allows(finding));
    }
    if let Some(baseline_path) = baseline_path {
        let baseline = baseline::Baseline::load(&baseline_path)?;
        report.findings = baseline.suppress(report.findings);
    }
    let mut stdout = io::stdout().lock();
    render::write_report(&report, format, &mut stdout).map_err(AppError::Output)?;
    if let Some(message) = report.gate_failure() {
        return Err(AppError::Gate(message));
    }
    Ok(())
}

fn run_baseline(args: impl Iterator<Item = String>) -> Result<(), AppError> {
    let mut paths = Vec::new();
    let mut config = None;
    let mut output = None;
    let mut args = args;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" => {
                let Some(value) = args.next() else {
                    return Err(AppError::Usage(
                        "option `--config` requires a path".to_owned(),
                    ));
                };
                config = Some(PathBuf::from(value));
            }
            "--output" => {
                let Some(value) = args.next() else {
                    return Err(AppError::Usage(
                        "option `--output` requires a path".to_owned(),
                    ));
                };
                output = Some(PathBuf::from(value));
            }
            value if value.starts_with('-') => {
                return Err(AppError::Usage(format!("unknown option `{value}`")));
            }
            value => paths.push(PathBuf::from(value)),
        }
    }
    let Some(output) = output else {
        return Err(AppError::Usage(format!(
            "option `--output` is required; usage: {BIN} baseline <path>... --output <path> [--config path]"
        )));
    };
    if paths.is_empty() {
        return Err(AppError::Usage(format!(
            "expected at least one path; usage: {BIN} baseline <path>... --output <path> [--config path]"
        )));
    }

    let report = check::run(&paths, config.as_deref())?;
    baseline::write(&output, &report.findings)?;
    Ok(())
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
        return Err(AppError::Usage(format!(
            "expected exactly one corpus path; usage: {BIN} calibrate <corpus> [--format json] [--gate]"
        )));
    }

    let report = corpus::calibrate(&paths[0])?;
    let mut stdout = io::stdout().lock();
    render::write_json(&report, &mut stdout).map_err(AppError::Output)?;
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
            "unsupported format `{value}` for calibrate; expected `json`"
        )))
    }
}

#[derive(Debug)]
enum AppError {
    Usage(String),
    Check(CheckError),
    Corpus(CorpusError),
    Baseline(BaselineError),
    Diff(DiffError),
    Gate(String),
    Output(render::RenderError),
}

impl fmt::Display for AppError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(message) => formatter.write_str(message),
            Self::Check(error) => error.fmt(formatter),
            Self::Corpus(error) => error.fmt(formatter),
            Self::Baseline(error) => error.fmt(formatter),
            Self::Diff(error) => error.fmt(formatter),
            Self::Gate(message) => formatter.write_str(message),
            Self::Output(error) => write!(formatter, "cannot write report: {error}"),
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

impl From<BaselineError> for AppError {
    fn from(error: BaselineError) -> Self {
        Self::Baseline(error)
    }
}

impl From<DiffError> for AppError {
    fn from(error: DiffError) -> Self {
        Self::Diff(error)
    }
}
