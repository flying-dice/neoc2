//! `native-release`: records, stages and reports the native modules of a package. It publishes nothing.

use std::{env, path::Path, process::ExitCode};

use native_release::{Package, record, report, stage};

const USAGE: &str = "\
usage: native-release record PACKAGE LIBRARY SOURCE ASSETS
       native-release stage PACKAGE ASSETS SOURCE OUTPUT [--allow-missing]
       native-release report PACKAGE RESULTS [--require-all]";

fn main() -> ExitCode {
    let arguments: Vec<_> = env::args().skip(1).collect();
    let arguments: Vec<_> = arguments.iter().map(String::as_str).collect();
    run(&arguments).unwrap_or_else(|error| {
        eprintln!("{error}");
        ExitCode::FAILURE
    })
}

fn run(arguments: &[&str]) -> Result<ExitCode, String> {
    let path = Path::new;
    match *arguments {
        ["record", package, library, source, assets] => {
            let record = record(path(package), path(library), source, path(assets))?;
            println!("recorded {}", record.system);
        }
        ["stage", package, assets, source, output, ref flags @ ..]
            if matches!(flags, [] | ["--allow-missing"]) =>
        {
            let staged = stage(
                path(package),
                path(assets),
                source,
                path(output),
                !flags.is_empty(),
            )?;
            for record in staged.records {
                let interface = if record.needs_v2 { 2 } else { 1 };
                let glibc = record.glibc.map(|version| format!(", glibc {version}"));
                println!(
                    "{}: needs interface v{interface}, kinds up to {}{}",
                    record.system,
                    record.highest_kind,
                    glibc.unwrap_or_default()
                );
            }
            for system in staged.missing {
                println!("{system}: unverified, it has no asset");
            }
        }
        ["report", package, results, ref flags @ ..] if matches!(flags, [] | ["--require-all"]) => {
            let systems = Package::read(path(package))?.systems;
            let (table, is_good) = report(&systems, path(results), !flags.is_empty())?;
            print!("{table}");
            if !is_good {
                return Ok(ExitCode::FAILURE);
            }
        }
        _ => return Err(USAGE.to_owned()),
    }
    Ok(ExitCode::SUCCESS)
}
