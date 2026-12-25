//! What Linux says about each processor in `/proc`. For other systems, no safe crate gives the times.

use std::{fs, iter, str::FromStr};

use crate::error::Error;

/// Seven texts for each processor, one behind the other: model, speed, user, nice, system, idle and irq. The speed is in
/// MHz. The others are for how many milliseconds since the start of the system it has worked for programs, for such that
/// give way to others, for the system itself, for nobody, and for interrupts. It is one flat list of texts, because
/// `luau-vm` gives scripts no other lists.
pub fn processors() -> Result<Vec<String>, Error> {
    let statistics = read("/proc/stat")?;
    let about_all = read("/proc/cpuinfo")?;
    let about_each = about_all.split("\n\n").chain(iter::repeat(""));
    let processors = times(&statistics).zip(about_each);
    let described = processors.flat_map(|([user, nice, system, idle, _, irq], about)| {
        let model = field(about, "model name").unwrap_or("unknown").to_owned();
        let speed = field(about, "cpu MHz").map_or(0.0, number);
        let numbers = [speed, user, nice, system, idle, irq].map(|number| number.to_string());
        iter::once(model).chain(numbers)
    });
    Ok(described.collect())
}

fn read(file: &'static str) -> Result<String, Error> {
    fs::read_to_string(file).map_err(|error| Error::Path {
        action: "Error reading about the processors from",
        path: file.into(),
        error,
    })
}

/// Of each processor: user, nice, system, idle, iowait and irq.
fn times(statistics: &str) -> impl Iterator<Item = [f64; 6]> {
    /// Linux counts in hundredths of a second for programs, whatever it uses itself.
    const MILLISECONDS: f64 = 10.0;

    let lines = statistics.lines().filter_map(|line| {
        let (name, times) = line.strip_prefix("cpu")?.split_once(' ')?;
        // The line without a number is for all of them.
        (!name.is_empty()).then_some(times)
    });
    lines.map(|line| {
        let mut times = line.split(' ').map(|time| number(time) * MILLISECONDS);
        [(); 6].map(|()| times.next().unwrap_or_default())
    })
}

/// The value in a line such as `cpu MHz : 2100.000`.
fn field<'a>(about: &'a str, name: &str) -> Option<&'a str> {
    about.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        (key.trim_end() == name).then_some(value.trim_start())
    })
}

/// 0 if it is no number.
fn number(text: &str) -> f64 {
    f64::from_str(text).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_processor_has_its_times() {
        let statistics = "cpu  9 9 9 9 9 9\ncpu0 1 2 3 4 5 6 7\ncpu1 0 0 0 1 0 0\nintr 5\n";
        let expected = [
            [10.0, 20.0, 30.0, 40.0, 50.0, 60.0],
            [0.0, 0.0, 0.0, 10.0, 0.0, 0.0],
        ];
        assert_eq!(times(statistics).collect::<Vec<_>>(), expected);
    }

    #[test]
    fn a_field_is_found_by_its_whole_name() {
        let about = "model\t\t: 207\nmodel name\t: Pear: 3\n";
        assert_eq!(field(about, "model name"), Some("Pear: 3"));
        assert_eq!(field(about, "name"), None);
    }
}
