//! What Linux says about the computer, mostly in `/proc`. Each function looks in the places where libuv 1.50 looks, which Lute asks, so that it has the
//! same results.

use std::{fs, str::FromStr};

use rustix::{system, thread, time};

use crate::error::Error;

pub use processors::processors;

mod processors;

/// How many threads can run at once: one for each processor that this program may use, or fewer if its control group has a limit for the time of the
/// processors.
pub fn thread_count() -> u32 {
    let allowed = thread::sched_getaffinity(None).map(|set| set.count());
    let allowed =
        allowed.or_else(|_| std::thread::available_parallelism().map(|count| count.get() as u32));
    let allowed = allowed.unwrap_or(1);
    let group = read("/proc/self/cgroup");
    let read_in_groups = |file: &str| {
        let path = format!("/sys/fs/cgroup/{file}");
        // libuv has no room for a longer one, and finds nothing then.
        (path.len() < 256).then(|| read(&path))?
    };
    let share = group.and_then(|group| share_of_group(&group, read_in_groups));
    // Rounded down.
    share
        .map_or(allowed, |share| allowed.min(share as u32))
        .max(1)
}

/// How many processors a control group can use: its limit, times its weight in relation to the usual one. The weight is no limit really, but libuv counts
/// it. Nothing if something is missing.
fn share_of_group(group: &str, read: impl Fn(&str) -> Option<String>) -> Option<f64> {
    let number = |file: String| first_number::<f64>(&read(&file)?);
    let (limit, period, weight) = if let Some(path) = group.strip_prefix("0::/") {
        let path = path.lines().next()?;
        let limit = read(&format!("{path}/cpu.max"))?;
        let mut limit = limit.split_whitespace();
        let quota = limit.next()?;
        let quota = if quota.starts_with("max") {
            f64::INFINITY
        } else {
            quota.parse().ok()?
        };
        let weight = number(format!("{path}/cpu.weight"))? / 100.0;
        (quota, limit.next()?.parse().ok()?, weight)
    } else {
        let (_, path) = group.split_once(":cpu,")?;
        let path = path.lines().next()?;
        // A controller can stand in front of the path, such as `cpuacct:`. Then nothing is found, as in Lute.
        let limit = number(format!("{path}/cpu.cfs_quota_us"))?;
        let period = number(format!("{path}/cpu.cfs_period_us"))?;
        let weight = number(format!("{path}/cpu.shares"))? / 1024.0;
        (limit, period, weight)
    };
    (period > 0.0).then(|| limit / period * weight)
}

/// The name of this computer in its network.
pub fn host_name() -> Result<Vec<u8>, Error> {
    Ok(system::uname().nodename().to_bytes().to_owned())
}

/// How many seconds ago the system has started.
pub fn uptime() -> Result<f64, Error> {
    let seconds = read("/proc/uptime").and_then(|text| first_number(&text));
    Ok(seconds.unwrap_or_else(|| time::clock_gettime(time::ClockId::Boottime).tv_sec as f64))
}

/// The bytes of memory that this computer has.
pub fn total_memory() -> f64 {
    memory("MemTotal:", |system| system.totalram)
}

/// The bytes that programs can still get, also where the system now keeps parts of files.
pub fn free_memory() -> f64 {
    memory("MemAvailable:", |system| system.freeram)
}

fn memory(name: &str, otherwise: impl Fn(&system::Sysinfo) -> libc::c_ulong) -> f64 {
    let kibibytes = read("/proc/meminfo").and_then(|text| {
        let (_, value) = text.split_once(name)?;
        first_number::<u64>(value).filter(|&kibibytes| kibibytes > 0)
    });
    kibibytes.map_or_else(
        || {
            let system = system::sysinfo();
            otherwise(&system) as f64 * f64::from(system.mem_unit)
        },
        |kibibytes| kibibytes as f64 * 1024.0,
    )
}

fn first_number<T: FromStr>(text: &str) -> Option<T> {
    text.split_whitespace().next()?.parse().ok()
}

fn read(file: &str) -> Option<String> {
    fs::read_to_string(file).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_group_has_a_share_of_the_processors() {
        let share = |group, limit: &str, weight: &str| {
            share_of_group(group, |file| match file {
                "shop/cpu.max" | "shop/cpu.cfs_quota_us" => Some(limit.into()),
                "shop/cpu.weight" | "shop/cpu.shares" => Some(weight.into()),
                "shop/cpu.cfs_period_us" => Some("100000\n".into()),
                _ => None,
            })
        };
        assert_eq!(share("0::/shop\n", "250000 100000\n", "100\n"), Some(2.5));
        assert_eq!(share("0::/shop\n", "200000 100000\n", "50\n"), Some(1.0));
        assert_eq!(
            share("0::/shop\n", "max 100000\n", "1\n"),
            Some(f64::INFINITY)
        );
        assert_eq!(share("0::/market\n", "200000 100000\n", "100\n"), None);
        assert_eq!(share("3:cpu,shop\n", "400000\n", "512\n"), Some(2.0));
        assert_eq!(share("3:cpu,cpuacct:/shop\n", "400000\n", "512\n"), None);
    }
}
