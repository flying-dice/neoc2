//! What Linux says about each processor.

use std::{array, collections::BTreeMap, fs};

use super::{first_number, read};
use crate::error::Error;

/// Seven texts for each processor, one behind the other: model, speed, user, nice, system, idle and irq. The speed is in MHz. The last five are times since
/// the start of the system, in milliseconds: how long the processor has worked for programs, for programs with a lower priority, for the system itself, for
/// nobody, and for interrupts of the hardware.
///
/// Where the system does not say them, the model is `unknown` and the speed 0. It does not say how fast a virtual processor is.
pub fn processors() -> Result<Vec<Vec<u8>>, Error> {
    let statistics = fs::read_to_string("/proc/stat").map_err(Error::SystemInformation)?;
    let about = fs::read("/proc/cpuinfo").unwrap_or_default();
    let speed = |processor: u32| {
        let file = format!("/sys/devices/system/cpu/cpu{processor}/cpufreq/scaling_cur_freq");
        let kilohertz = read(&file).and_then(|text| first_number::<u64>(&text));
        kilohertz.unwrap_or(0) / 1000
    };
    Ok(describe(&statistics, &about, speed))
}

fn describe(statistics: &str, about: &[u8], speed: impl Fn(u32) -> u64) -> Vec<Vec<u8>> {
    let times = times(statistics);
    let models = models(about);
    let texts = times.iter().flat_map(|(processor, times)| {
        let model = models.get(processor).map_or(&b"unknown"[..], Vec::as_slice);
        let numbers = [speed(*processor)].into_iter().chain(*times);
        [model.to_owned()]
            .into_iter()
            .chain(numbers.map(|number| number.to_string().into_bytes()))
    });
    texts.collect()
}

/// Of each processor: user, nice, system, idle and irq.
fn times(statistics: &str) -> BTreeMap<u32, [u64; 5]> {
    /// Linux counts in hundredths of a second for programs, whatever it uses itself.
    const MILLISECONDS_PER_TICK: u64 = 10;

    // The first line is for all of them together.
    let lines = statistics.lines().skip(1).map_while(|line| {
        let (processor, times) = line.strip_prefix("cpu")?.split_once(' ')?;
        let mut times = times
            .split_whitespace()
            .map_while(|time| time.parse::<u64>().ok());
        let times: [_; 6] = array::from_fn(|_| times.next());
        let [user, nice, system, idle, _, irq] = times;
        let times = [user?, nice?, system?, idle?, irq?];
        Some((
            processor.parse().ok()?,
            times.map(|time| time.wrapping_mul(MILLISECONDS_PER_TICK)),
        ))
    });
    lines.collect()
}

/// What each processor is called. Nothing for one that the text does not mention.
///
/// This is what libuv does, step by step, because in a computer with processors of several models it does not give each its own: it looks for the name in
/// a list, and then takes the place behind the one where it has found it. So mostly all of them get the name of the first one.
fn models(about: &[u8]) -> BTreeMap<u32, Vec<u8>> {
    const LONGEST_NAME: usize = 63;

    let mut names: [&[u8]; 8] = [&[]; 8];
    names[0] = b"unknown";
    let mut places = Vec::new();
    let mut lines = about.split(|&byte| byte == b'\n');
    while let Some(processor) = lines.next().and_then(number_of_processor) {
        // One without a name even gets that of the next one, whose section is over then.
        let Some(name) = lines.by_ref().find_map(name_in_line) else {
            break;
        };
        let rest_of_section = lines.by_ref().take_while(|line| !line.is_empty());
        rest_of_section.for_each(drop);
        let found = names.iter().position(|known| name.starts_with(known));
        let place = found.map(|place| place + 1);
        if let Some(place) = place.filter(|&place| place < names.len()) {
            if names[place].is_empty() {
                names[place] = &name[..name.len().min(LONGEST_NAME)];
            }
            places.push((processor, place));
        }
    }
    let places = places.into_iter();
    places
        .map(|(processor, place)| (processor, names[place].to_owned()))
        .collect()
}

fn number_of_processor(line: &[u8]) -> Option<u32> {
    let line = str::from_utf8(line).ok()?;
    let (name, number) = line.split_once(':')?;
    (name.trim_end() == "processor").then(|| number.trim().parse().ok())?
}

/// The name of the model, if this is the line for it, which depends on the kind of processor.
fn name_in_line(line: &[u8]) -> Option<&[u8]> {
    let starts: &[&str] = if cfg!(target_arch = "aarch64") {
        &["CPU part\t: "]
    } else if cfg!(target_arch = "arm") {
        &["model name\t: ", "Processor\t: "]
    } else if cfg!(any(target_arch = "powerpc", target_arch = "powerpc64")) {
        &["cpu\t\t: "]
    } else if cfg!(any(target_arch = "mips", target_arch = "mips64")) {
        &["cpu model\t\t: "]
    } else if cfg!(target_arch = "loongarch64") {
        &["cpu family\t\t: "]
    } else {
        &["model name\t: "]
    };
    let name = starts
        .iter()
        .find_map(|start| line.strip_prefix(start.as_bytes()))?;
    Some(if cfg!(target_arch = "aarch64") {
        name_of_part(name)
    } else {
        name
    })
}

/// 64-bit processors of ARM only have a number.
fn name_of_part(number: &[u8]) -> &'static [u8] {
    let mut parts = PARTS_OF_ARM.iter();
    let part = parts.find(|(part, _)| part.as_bytes() == number);
    part.map_or(b"unknown", |(_, name)| name.as_bytes())
}

/// Those that libuv knows.
#[rustfmt::skip]
const PARTS_OF_ARM: [(&str, &str); 51] = [
    ("0x811", "ARM810"), ("0x920", "ARM920"), ("0x922", "ARM922"), ("0x926", "ARM926"),
    ("0x940", "ARM940"), ("0x946", "ARM946"), ("0x966", "ARM966"), ("0xa20", "ARM1020"),
    ("0xa22", "ARM1022"), ("0xa26", "ARM1026"), ("0xb02", "ARM11 MPCore"), ("0xb36", "ARM1136"),
    ("0xb56", "ARM1156"), ("0xb76", "ARM1176"), ("0xc05", "Cortex-A5"), ("0xc07", "Cortex-A7"),
    ("0xc08", "Cortex-A8"), ("0xc09", "Cortex-A9"), ("0xc0d", "Cortex-A17"),
    ("0xc0f", "Cortex-A15"), ("0xc0e", "Cortex-A17"), ("0xc14", "Cortex-R4"),
    ("0xc15", "Cortex-R5"), ("0xc17", "Cortex-R7"), ("0xc18", "Cortex-R8"),
    ("0xc20", "Cortex-M0"), ("0xc21", "Cortex-M1"), ("0xc23", "Cortex-M3"),
    ("0xc24", "Cortex-M4"), ("0xc27", "Cortex-M7"), ("0xc60", "Cortex-M0+"),
    ("0xd01", "Cortex-A32"), ("0xd03", "Cortex-A53"), ("0xd04", "Cortex-A35"),
    ("0xd05", "Cortex-A55"), ("0xd06", "Cortex-A65"), ("0xd07", "Cortex-A57"),
    ("0xd08", "Cortex-A72"), ("0xd09", "Cortex-A73"), ("0xd0a", "Cortex-A75"),
    ("0xd0b", "Cortex-A76"), ("0xd0c", "Neoverse-N1"), ("0xd0d", "Cortex-A77"),
    ("0xd0e", "Cortex-A76AE"), ("0xd13", "Cortex-R52"), ("0xd20", "Cortex-M23"),
    ("0xd21", "Cortex-M33"), ("0xd41", "Cortex-A78"), ("0xd42", "Cortex-A78AE"),
    ("0xd4a", "Neoverse-E1"), ("0xd4b", "Cortex-A78C"),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// The numbers that Linux gives, without the line for all processors together.
    const STATISTICS: &str =
        "cpu  9 9 9 9 9 9\ncpu0 1 2 3 4 5 6 7\ncpu2 0 0 0 1 0 0\nintr 5\ncpu3 1 1 1 1 1 1\n";

    #[test]
    fn each_processor_has_its_own_texts() {
        let speed = |processor| if processor == 2 { 2100 } else { 0 };
        let texts = describe(STATISTICS, b"", speed);
        let texts: Vec<_> = texts
            .iter()
            .map(|text| str::from_utf8(text).unwrap())
            .collect();
        let expected = [
            ["unknown", "0", "10", "20", "30", "40", "60"],
            ["unknown", "2100", "0", "0", "0", "10", "0"],
        ];
        assert_eq!(texts, expected.concat());
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn the_names_of_models_are_as_in_lute() {
        let about = "processor\t: 0\nmodel\t\t: 2\nmodel name\t: Pear\nflags\t\t: a\n\nprocessor\t: 1\n\nprocessor\t: 3\nmodel name\t: Plum\n\n";
        let models = models(about.as_bytes());
        assert_eq!(
            models,
            [(0, b"Pear".to_vec()), (1, b"Pear".to_vec())].into()
        );
    }

    #[test]
    fn a_number_of_arm_has_a_name() {
        assert_eq!(name_of_part(b"0xd0c"), b"Neoverse-N1");
        assert_eq!(name_of_part(b"0xd0"), b"unknown");
    }
}
