//! Compares whole reports with the expected ones. After a change that is meant, `ACCEPT=1` writes the new
//! ones, and the difference shows what it does.

mod common;

use std::{collections::BTreeMap, env, fs, path::Path};

use tempfile::TempDir;

use common::{LUAU_VM, ask, compile};

const SAMPLES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sample");

#[test]
fn paths() {
    check_sample("paths");
}

#[test]
fn signatures() {
    check_sample("signatures");
}

#[test]
fn hostile() {
    check_sample("hostile");
}

/// All that scripts get of std, and none of it lost.
#[test]
fn std_offers() {
    let report = report("std", &LUAU_VM);
    // Each system and each processor has its own functions there.
    let is_everywhere =
        |line: &&str| !line.contains("`std::os::") && !line.contains("`std::arch::");
    let offers = report
        .lines()
        .filter(|line| line.contains("`: offered as `"))
        .filter(is_everywhere);
    check(
        "std",
        &offers.map(|line| format!("{line}\n")).collect::<String>(),
    );
}

/// std passes on most of these two. So a function that is lost in one of them has another answer there.
#[test]
fn core_and_alloc_offer_the_same_as_std() {
    let std = functions("std");
    for part in ["core", "alloc"] {
        let mut offers = 0;
        for (path, answer) in functions(part) {
            let in_std = std.get(&path.replacen(part, "std", 1)).map(String::as_str);
            let [offer, offer_of_std] = [Some(&*answer), in_std]
                .map(|of| of.filter(|answer| answer.starts_with("offered")));
            assert!(
                in_std.is_none() && offer.is_none() || offer == offer_of_std,
                "{path}: {answer}, but {in_std:?}"
            );
            offers += usize::from(offer.is_some());
        }
        assert!(offers > 0, "{part} offers nothing");
    }
}

/// What the report says of each function of one of Rust's own crates.
fn functions(crate_name: &str) -> BTreeMap<String, String> {
    let report = report(crate_name, &LUAU_VM);
    let functions = report.lines().filter_map(|line| {
        let (kind, rest) = line.strip_prefix("- ")?.split_once('`')?;
        let (path, answer) = rest.split_once("`: ")?;
        let is_function = matches!(kind, "function " | "method " | "associated function ");
        is_function.then(|| (path.to_owned(), answer.to_owned()))
    });
    functions.collect()
}

fn check_sample(name: &str) {
    let folder = TempDir::new().unwrap();
    let base = ["--extern=base".to_owned()];
    for (sample, arguments) in [("lower", &[][..]), ("base", &[]), (name, &base)] {
        let source = Path::new(SAMPLES).join(sample).with_extension("rs");
        compile(&source, folder.path(), arguments);
    }
    let folder = format!("-L{}", folder.path().display());
    check(name, &report(name, &[&LUAU_VM[..], &[folder]].concat()));
}

fn report(crate_name: &str, arguments: &[String]) -> String {
    let output = ask(crate_name, arguments);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn check(name: &str, report: &str) {
    let file = Path::new(SAMPLES).join(format!("expected-{name}.md"));
    if env::var_os("ACCEPT").is_some() {
        fs::write(&file, report).unwrap();
    }
    let expected = fs::read_to_string(&file).unwrap().replace("\r\n", "\n");
    let differences: Vec<_> = lines_of_one(report, &expected, '+')
        .chain(lines_of_one(&expected, report, '-'))
        .collect();
    assert!(
        expected == report,
        "the report of {name} has changed:\n{}",
        differences.join("\n")
    );
}

/// The lines that only the first text has.
fn lines_of_one<'a>(one: &'a str, other: &'a str, sign: char) -> impl Iterator<Item = String> {
    let others: std::collections::HashSet<_> = other.lines().collect();
    one.lines()
        .filter(move |line| !others.contains(line))
        .map(move |line| format!("{sign} {line}"))
}
