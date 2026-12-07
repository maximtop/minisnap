use std::env;
use std::fs;
use std::process::ExitCode;

use minisnap_core::update::version::{AppVersion, NightlyDate, ReleaseVersion};

/// Command that allocates the next nightly version.
const NIGHTLY_VERSION_COMMAND: &str = "nightly-version";

/// Option that carries the release base version.
const BASE_FLAG: &str = "--base";

/// Option that carries the UTC build date.
const DATE_FLAG: &str = "--date";

/// Option that carries a file with one existing tag per line.
const TAGS_FILE_FLAG: &str = "--tags-file";

/// Arguments of the `nightly-version` command.
#[derive(Debug)]
struct NightlyArgs {
    base: ReleaseVersion,
    date: NightlyDate,
    tags_file: String,
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match run(&args) {
        Ok(output) => {
            print!("{output}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<String, String> {
    let (command, rest) = args.split_first().ok_or_else(usage)?;

    match command.as_str() {
        NIGHTLY_VERSION_COMMAND => nightly_version(rest),
        other => Err(format!("unknown command `{other}`\n{}", usage())),
    }
}

fn nightly_version(args: &[String]) -> Result<String, String> {
    let nightly = parse_nightly_args(args)?;
    let tags = read_tags(&nightly.tags_file)?;
    let version = AppVersion::next_nightly(nightly.base, nightly.date, &tags)
        .map_err(|error| error.to_string())?;
    let bundle_version = version
        .bundle_version()
        .ok_or_else(|| "the nightly version has no bundle version".to_string())?;

    Ok(format!(
        "version={}\ntag={}\nbundle_version={bundle_version}\n",
        version.short_version(),
        version.tag()
    ))
}

fn parse_nightly_args(args: &[String]) -> Result<NightlyArgs, String> {
    let mut base = None;
    let mut date = None;
    let mut tags_file = None;
    let mut index = 0;

    while index < args.len() {
        let flag = &args[index];
        let value = args
            .get(index + 1)
            .ok_or_else(|| format!("`{flag}` needs a value\n{}", usage()))?;

        match flag.as_str() {
            BASE_FLAG => {
                base = Some(
                    ReleaseVersion::parse(value)
                        .map_err(|error| format!("invalid base version: {error}\n{}", usage()))?,
                );
            }
            DATE_FLAG => {
                date = Some(
                    NightlyDate::parse(value)
                        .map_err(|error| format!("invalid date: {error}\n{}", usage()))?,
                );
            }
            TAGS_FILE_FLAG => tags_file = Some(value.clone()),
            other => return Err(format!("unknown option `{other}`\n{}", usage())),
        }

        index += 2;
    }

    Ok(NightlyArgs {
        base: base.ok_or_else(|| format!("`{BASE_FLAG}` is missing\n{}", usage()))?,
        date: date.ok_or_else(|| format!("`{DATE_FLAG}` is missing\n{}", usage()))?,
        tags_file: tags_file
            .ok_or_else(|| format!("`{TAGS_FILE_FLAG}` is missing\n{}", usage()))?,
    })
}

fn read_tags(path: &str) -> Result<Vec<String>, String> {
    let contents =
        fs::read_to_string(path).map_err(|error| format!("cannot read `{path}`: {error}"))?;

    Ok(contents
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect())
}

fn usage() -> String {
    format!(
        "usage: xtask {NIGHTLY_VERSION_COMMAND} \
         {BASE_FLAG} <X.Y.Z> {DATE_FLAG} <YYYYMMDD> {TAGS_FILE_FLAG} <path>"
    )
}

#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;
