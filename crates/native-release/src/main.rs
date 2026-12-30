//! `native-release`: records, stages and reports the native modules of a package. It publishes nothing.

use std::{env, ffi::OsString, path::Path, process::ExitCode};

use native_release::{Package, record, report, stage};

const USAGE: &str = "\
usage: native-release record PACKAGE SOURCE ASSETS [CARGO_ARGUMENT...]
       native-release stage PACKAGE ASSETS SOURCE OUTPUT [--allow-missing]
       native-release report PACKAGE SOURCE RESULTS [--require-all]";

fn main() -> ExitCode {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    run(&arguments).unwrap_or_else(|error| {
        eprintln!("{error}");
        ExitCode::FAILURE
    })
}

fn run(arguments: &[OsString]) -> Result<ExitCode, String> {
    let (command, arguments) = arguments.split_first().ok_or(USAGE)?;
    let path = Path::new;
    let is_flag = |flags: &[OsString], flag: &str| matches!(flags, [] | [_] if flags.iter().all(|one| one == flag));
    match (command.to_str(), arguments) {
        (Some("record"), [package, source, assets, cargo @ ..]) => {
            let record = record(path(package), text(source)?, path(assets), cargo)?;
            println!("recorded {}", record.system);
        }
        (Some("stage"), [package, assets, source, output, flags @ ..])
            if is_flag(flags, "--allow-missing") =>
        {
            let staged = stage(
                path(package),
                path(assets),
                text(source)?,
                path(output),
                !flags.is_empty(),
            )?;
            for record in staged.records {
                let interface = if record.needs_v2 { 2 } else { 1 };
                let glibc = record.glibc.map(|version| format!(", glibc {version}"));
                println!(
                    "{}: needs interface v{interface}, kinds {:?}, flags {:#b}, needs = {:?}{}",
                    record.system,
                    record.kinds,
                    record.flags,
                    record.needs,
                    glibc.unwrap_or_default()
                );
            }
            for system in staged.missing {
                println!("{system}: unverified, it has no asset");
            }
        }
        (Some("report"), [package, source, results, flags @ ..])
            if is_flag(flags, "--require-all") =>
        {
            let systems = Package::read(path(package))?.systems;
            let require_all = !flags.is_empty();
            let (table, is_good) = report(&systems, text(source)?, path(results), require_all)?;
            print!("{table}");
            if !is_good {
                return Ok(ExitCode::FAILURE);
            }
        }
        _ => return Err(USAGE.to_owned()),
    }
    Ok(ExitCode::SUCCESS)
}

/// Paths can be any bytes, but what is compared with a record or a file is text.
fn text(argument: &OsString) -> Result<&str, String> {
    let text = argument.to_str();
    text.ok_or_else(|| format!("{argument:?} is not UTF-8"))
}
