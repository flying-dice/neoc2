//! Compares generated files with those in the repository.

use std::{collections::HashSet, env, fs, path::Path};

/// Compares a file of the repository with what is printed now, or writes it with `ACCEPT=1`.
pub fn check_file(file: &Path, printed: &str) {
    if env::var_os("ACCEPT").is_some_and(|accept| accept == "1") {
        fs::write(file, printed).unwrap();
    }
    let expected = fs::read_to_string(file).unwrap().replace("\r\n", "\n");
    let lines = printed.lines().zip(expected.lines());
    let same = lines.take_while(|(line, other)| line == other).count();
    let differences: Vec<_> = lines_only_in(printed, &expected, '+')
        .chain(lines_only_in(&expected, printed, '-'))
        .collect();
    assert!(
        expected == printed,
        "{} has changed from line {} on. Lines that only one of the two has:\n{}",
        file.display(),
        same + 1,
        differences.join("\n")
    );
}

fn lines_only_in<'a>(one: &'a str, other: &'a str, sign: char) -> impl Iterator<Item = String> {
    let others: HashSet<_> = other.lines().collect();
    one.lines()
        .filter(move |line| !others.contains(line))
        .map(move |line| format!("{sign} {line}"))
}
