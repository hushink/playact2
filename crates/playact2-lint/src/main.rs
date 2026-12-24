use std::path::PathBuf;
use std::process::ExitCode;

use playact2_lint::{LintConfig, LintReport, Linter};

enum Format {
    Text,
    Json,
}

enum Action {
    Help,
    ListRules,
    Lint(Options),
}

struct Options {
    format: Format,
    deny_warnings: bool,
    config: LintConfig,
    files: Vec<PathBuf>,
}

fn usage() -> &'static str {
    "Usage: playact2-lint [OPTIONS] <FILE>...

Lint playact2 behavior tree XML files.

Options:
  --format <text|json>        Output format (default: text)
  --disable <RULE>[,<RULE>]   Disable one or more rules (repeatable)
  --deny-warnings             Exit with code 1 when warnings are present
  --list-rules                Print all rules and exit
  -h, --help                  Print this help and exit

Exit codes: 0 clean, 1 lint errors (or warnings with --deny-warnings), 2 usage/IO error"
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Action, String> {
    let mut format = Format::Text;
    let mut deny_warnings = false;
    let mut list_rules = false;
    let mut config = LintConfig::new();
    let mut files = Vec::new();
    let mut pending_disable: Vec<String> = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Action::Help),
            "--list-rules" => list_rules = true,
            "--deny-warnings" => deny_warnings = true,
            "--format" => {
                let value = iter
                    .next()
                    .ok_or_else(|| "--format requires a value (text|json)".to_string())?;
                format = match value.as_str() {
                    "text" => Format::Text,
                    "json" => Format::Json,
                    other => {
                        return Err(format!(
                            "unsupported format '{other}'; expected text or json"
                        ));
                    }
                };
            }
            "--disable" => {
                let value = iter
                    .next()
                    .ok_or_else(|| "--disable requires a rule id".to_string())?;
                for rule in value.split(',') {
                    let rule = rule.trim();
                    if !rule.is_empty() {
                        pending_disable.push(rule.to_string());
                    }
                }
            }
            other if other.starts_with("--") => {
                return Err(format!("unknown option '{other}'"));
            }
            path => files.push(PathBuf::from(path)),
        }
    }
    for rule in pending_disable {
        config = config.disable(rule);
    }
    if list_rules {
        return Ok(Action::ListRules);
    }
    if files.is_empty() {
        return Err("no input files".to_string());
    }
    Ok(Action::Lint(Options {
        format,
        deny_warnings,
        config,
        files,
    }))
}

fn main() -> ExitCode {
    let action = match parse_args(std::env::args().skip(1)) {
        Ok(action) => action,
        Err(message) => {
            eprintln!("error: {message}");
            eprintln!("{}", usage());
            return ExitCode::from(2);
        }
    };
    match action {
        Action::Help => {
            println!("{}", usage());
            ExitCode::SUCCESS
        }
        Action::ListRules => {
            for rule in playact2_lint::rules() {
                println!(
                    "{:<30} {:<8} {}",
                    rule.id,
                    rule.severity.as_str(),
                    rule.description
                );
            }
            ExitCode::SUCCESS
        }
        Action::Lint(options) => run_lint(options),
    }
}

fn run_lint(options: Options) -> ExitCode {
    let linter = Linter::with_config(options.config);
    let mut reports: Vec<(PathBuf, LintReport)> = Vec::new();
    for path in &options.files {
        match linter.lint_file(path) {
            Ok(report) => reports.push((path.clone(), report)),
            Err(err) => {
                eprintln!("error: {}: {err}", path.display());
                return ExitCode::from(2);
            }
        }
    }

    match options.format {
        Format::Text => {
            for (path, report) in &reports {
                if report.is_clean() {
                    continue;
                }
                println!("{}", report.render(Some(&path.to_string_lossy())));
            }
        }
        Format::Json => {
            let files: Vec<serde_json::Value> = reports
                .iter()
                .map(|(path, report)| {
                    serde_json::json!({
                        "path": path.to_string_lossy(),
                        "diagnostics": report.diagnostics,
                    })
                })
                .collect();
            let document = serde_json::json!({ "files": files });
            match serde_json::to_string_pretty(&document) {
                Ok(text) => println!("{text}"),
                Err(err) => {
                    eprintln!("error: failed to serialize JSON output: {err}");
                    return ExitCode::from(2);
                }
            }
        }
    }

    let has_errors = reports.iter().any(|(_, report)| report.has_errors());
    let has_warnings = reports.iter().any(|(_, report)| report.has_warnings());
    if has_errors || (options.deny_warnings && has_warnings) {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}
