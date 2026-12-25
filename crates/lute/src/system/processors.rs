//! What Linux says about each processor in `/proc`. For other systems, no safe crate gives the times.

use std::{array, collections::HashMap, fs, io, iter, str::FromStr};

use crate::error::Error;

/// Seven texts for each processor, one behind the other: model, speed, user, nice, system, idle and irq. The speed is in
/// MHz. The last five are times since the start of the system, in milliseconds: how long the processor has worked for
/// programs, for programs with a lower priority, for the system itself, for nobody, and for interrupts of the hardware.
/// Where the system does not say them, the model is `unknown` and the speed 0.
///
/// It is one flat list of texts, because `luau-vm` gives scripts no other lists. Only Linux says all this: [`Error::Path`] on
/// any other system.
pub fn processors() -> Result<Vec<String>, Error> {
    if !cfg!(target_os = "linux") {
        return Err(Error::Path {
            action: "Error reading about the processors, which only works on Linux, from",
            path: "/proc/stat".into(),
            error: io::ErrorKind::Unsupported.into(),
        });
    }
    let (statistics, cpu_info) = (read("/proc/stat")?, read("/proc/cpuinfo")?);
    Ok(describe_processors(&statistics, &cpu_info))
}

/// In the order of the statistics. Both files have the number of each processor, and one can be gone from the second.
fn describe_processors(statistics: &str, cpu_info: &str) -> Vec<String> {
    let sections = cpu_info.split("\n\n");
    let sections = sections.filter_map(|section| Some((field(section, "processor")?, section)));
    let sections: HashMap<_, _> = sections.collect();
    let processor_fields = |(processor, [user, nice, system, idle, _, irq]): (&str, [f64; 6])| {
        let section = sections.get(processor).copied().unwrap_or_default();
        // PowerPC has other names for them, and the unit behind the speed.
        let model = field(section, "model name").or(field(section, "cpu"));
        let speed = field(section, "cpu MHz").or(field(section, "clock"));
        let speed = speed.map_or(0.0, |speed| number(speed.trim_end_matches("MHz")));
        let model = model.unwrap_or("unknown").to_owned();
        let numbers = [speed, user, nice, system, idle, irq].map(|number| number.to_string());
        iter::once(model).chain(numbers)
    };
    times(statistics).flat_map(processor_fields).collect()
}

fn read(file: &'static str) -> Result<String, Error> {
    fs::read_to_string(file).map_err(|error| Error::Path {
        action: "Error reading about the processors from",
        path: file.into(),
        error,
    })
}

/// Of each processor its number, and user, nice, system, idle, iowait and irq.
fn times(statistics: &str) -> impl Iterator<Item = (&str, [f64; 6])> {
    /// Linux counts in hundredths of a second for programs, whatever it uses itself.
    const MILLISECONDS_PER_TICK: f64 = 10.0;

    let lines = statistics.lines().filter_map(|line| {
        let (processor, times) = line.strip_prefix("cpu")?.split_once(' ')?;
        // The line without a number is for all of them.
        (!processor.is_empty()).then_some((processor, times))
    });
    lines.map(|(processor, times)| {
        let mut times = times
            .split(' ')
            .map(|time| number(time) * MILLISECONDS_PER_TICK);
        (
            processor,
            array::from_fn(|_| times.next().unwrap_or_default()),
        )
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
    fn each_processor_has_its_own_texts() {
        let statistics = "cpu  9 9 9 9 9 9\ncpu0 1 2 3 4 5 6 7\ncpu2 0 0 0 1 0 0\nintr 5\n";
        let about = "processor\t: 1\nmodel name\t: Plum\n\nprocessor\t: 2\nmodel name\t: Pear\ncpu MHz\t: 2.5\n";
        let expected = [
            ["unknown", "0", "10", "20", "30", "40", "60"],
            ["Pear", "2.5", "0", "0", "0", "10", "0"],
        ];
        assert_eq!(describe_processors(statistics, about), expected.concat());
    }

    #[test]
    fn a_powerpc_has_a_model_and_a_speed() {
        let about = "processor\t: 0\ncpu\t\t: POWER9\nclock\t\t: 3800.5MHz\n";
        let texts = describe_processors("cpu0 0 0 0 0 0 0\n", about);
        assert_eq!(texts[..2], ["POWER9", "3800.5"]);
    }

    #[test]
    fn a_field_is_found_by_its_whole_name() {
        let about = "model\t\t: 207\nmodel name\t: Pear: 3\n";
        assert_eq!(field(about, "model name"), Some("Pear: 3"));
        assert_eq!(field(about, "name"), None);
    }
}
