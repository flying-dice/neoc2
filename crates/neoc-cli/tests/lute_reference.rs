//! Compares what scripts print on neoc with what they printed on the real Lute 1.0.0. `tests/lute-1.0.0` has the scripts, and Lute's
//! output next to them. Nothing here can write that output: it only comes from Lute.

use std::{
    collections::HashMap,
    env,
    fs::{self, File},
    path::Path,
    process::Command,
    time::{Duration, UNIX_EPOCH},
};

use tempfile::TempDir;

const DIR: &str = "tests/lute-1.0.0";

#[test]
fn time_gives_what_it_gives_in_lute() {
    compare("time");
}

/// Its seconds have no room in an `int`. The real Lute prints the same.
#[test]
fn a_file_can_be_from_a_later_year_than_2038() {
    let dir = TempDir::new().unwrap();
    let time = UNIX_EPOCH + Duration::from_millis(2_208_988_800_750);
    let file = File::create(dir.path().join("pears")).unwrap();
    file.set_modified(time).unwrap();
    let script = "print(require('@lute/fs').stat('pears').modified)";
    fs::write(dir.path().join("main.luau"), script).unwrap();
    let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
    neoc.args(["-A", "main.luau"]).current_dir(&dir);
    let output = neoc.env_remove("NEOC_ALLOW").output().unwrap();
    let printed = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(printed.trim_end(), "2208988800.750000000", "{stderr}");
}

/// Each line is `expression => result`.
fn compare(name: &str) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(DIR);
    let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
    neoc.args(["-A", &format!("{name}.luau")]).current_dir(&dir);
    let output = neoc.env_remove("NEOC_ALLOW").output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    let printed = String::from_utf8(output.stdout).unwrap();

    let read = |file: String| fs::read_to_string(dir.join(file)).unwrap();
    let (in_lute, differences) = (
        read(format!("{name}.txt")),
        read(format!("{name}-differences.txt")),
    );
    let mut differences: HashMap<_, _> = (differences.lines())
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| (expression(line), line))
        .collect();

    let mut wrong = vec![];
    for (line, in_lute) in printed.lines().zip(in_lute.lines()) {
        match differences.remove(expression(in_lute)) {
            Some(_) if line == in_lute => {
                wrong.push(format!("As in Lute now, so no difference: {line}"));
            }
            Some(expected) if line != expected => {
                wrong.push(format!("Difference: {expected}\nneoc: {line}"));
            }
            None if line != in_lute => wrong.push(format!("Lute: {in_lute}\nneoc: {line}")),
            _ => {}
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
    assert_eq!(printed.lines().count(), in_lute.lines().count());
    assert!(differences.is_empty(), "not printed: {differences:?}");
}

fn expression(line: &str) -> &str {
    line.split(" => ").next().unwrap_or(line)
}
