//! CPU pinning: one physical core per bot (`PLAN.md` Addendum B,
//! `AGENT_SPEC.md` §2.1).
//!
//! The plan is made from the machine's own layout, read from `/sys` when a
//! match starts, never from a hardcoded table: the lab machines are not all
//! one model, and the layout differs in ways that matter. On the reference
//! i5-14600 the two hardware threads of a core are neighbours (cpu0 and cpu1)
//! and half the cores are slower; on frosted-flakes every core is the same
//! and the two threads of core 0 are cpu0 and cpu8.
//!
//! The rules, in order:
//!
//! 1. Only CPUs this process may run on count, so `taskset` and cgroup limits
//!    are respected.
//! 2. Only the fastest type of core is used. A bot is never seated on a
//!    slower core than its opponents; if there are not enough fast cores the
//!    match runs unpinned and says so, rather than run unfairly.
//! 3. One logical CPU per physical core, so no two bots share a core's
//!    execution units and cache, and the other hardware thread stays idle.
//! 4. The core holding cpu0 is left to the operating system when there is a
//!    spare, since interrupts and housekeeping land there by default.
//!
//! What pinning is not: exclusive, or unbreakable. Other users' processes can
//! still be scheduled on a bot's core, and a process may widen its own
//! affinity again. It makes "one core per bot" the default a bot gets, not
//! something the kernel forbids it to escape.

use std::collections::BTreeMap;

/// One logical CPU, as the kernel describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cpu {
    pub id: usize,
    /// Every logical CPU on the same physical core, this one included.
    pub siblings: Vec<usize>,
    /// Highest clock this CPU can reach, in kHz; 0 when the kernel does not say.
    pub max_khz: u64,
}

/// Where each seat's bot will run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pinning {
    /// Seat `i` is pinned to logical CPU `cpus[i]`.
    Pinned(Vec<usize>),
    /// Nothing is pinned, for the reason given.
    Unpinned(String),
}

impl Pinning {
    /// The CPU for a seat, or `None` when unpinned.
    pub fn cpu(&self, seat: usize) -> Option<usize> {
        match self {
            Pinning::Pinned(cpus) => cpus.get(seat).copied(),
            Pinning::Unpinned(_) => None,
        }
    }

    /// One line for a match report.
    pub fn describe(&self) -> String {
        match self {
            Pinning::Pinned(cpus) => {
                let seats: Vec<String> = cpus
                    .iter()
                    .enumerate()
                    .map(|(seat, cpu)| format!("seat {seat} -> cpu{cpu}"))
                    .collect();
                format!("pinned, one core per bot: {}", seats.join(", "))
            }
            Pinning::Unpinned(why) => format!("UNPINNED: {why}"),
        }
    }
}

/// Parse a kernel CPU list such as `0-3,8,10-11`.
pub fn parse_cpu_list(s: &str) -> Option<Vec<usize>> {
    let mut out = Vec::new();
    for part in s.trim().split(',').filter(|p| !p.is_empty()) {
        match part.split_once('-') {
            Some((a, b)) => {
                let (a, b): (usize, usize) = (a.parse().ok()?, b.parse().ok()?);
                if a > b {
                    return None;
                }
                out.extend(a..=b);
            }
            None => out.push(part.parse().ok()?),
        }
    }
    Some(out)
}

/// Choose one CPU for each of `seats` bots, by the rules in the module
/// comment. Pure, so it can be checked against layouts other than this
/// machine's.
pub fn plan_for(cpus: &[Cpu], allowed: &[usize], seats: usize) -> Pinning {
    let usable: Vec<&Cpu> = cpus.iter().filter(|c| allowed.contains(&c.id)).collect();
    let Some(fastest) = usable.iter().map(|c| c.max_khz).max() else {
        return Pinning::Unpinned("no CPUs are visible to this process".into());
    };

    // Each physical core is named by its lowest-numbered hardware thread,
    // and represented by its lowest-numbered thread this process may use.
    let mut cores: BTreeMap<usize, usize> = BTreeMap::new();
    for c in usable.iter().filter(|c| c.max_khz == fastest) {
        let core = c.siblings.iter().copied().min().unwrap_or(c.id).min(c.id);
        let cpu = cores.entry(core).or_insert(c.id);
        *cpu = (*cpu).min(c.id);
    }

    if cores.len() < seats {
        let slower = usable.iter().any(|c| c.max_khz < fastest);
        return Pinning::Unpinned(format!(
            "{seats} bots but only {} {}physical core{} available{}",
            cores.len(),
            if slower { "of the fastest type of " } else { "" },
            if cores.len() == 1 { "" } else { "s" },
            if slower { "; no bot is put on a slower core than another" } else { "" },
        ));
    }
    if cores.len() > seats {
        cores.remove(&0);
    }
    Pinning::Pinned(cores.values().copied().take(seats).collect())
}

/// Plan for `seats` bots on this machine.
pub fn plan(seats: usize) -> Pinning {
    match (read_topology(), allowed_cpus()) {
        (Ok(cpus), Ok(allowed)) => plan_for(&cpus, &allowed, seats),
        (Err(e), _) | (_, Err(e)) => Pinning::Unpinned(format!("cannot read the CPU layout ({e})")),
    }
}

#[cfg(target_os = "linux")]
pub use linux::{allowed_cpus, pin_current, read_topology};

#[cfg(not(target_os = "linux"))]
pub use other::{allowed_cpus, pin_current, read_topology};

#[cfg(target_os = "linux")]
mod linux {
    use super::{parse_cpu_list, Cpu};
    use std::io;
    use std::path::Path;

    /// Every logical CPU the kernel lists, with its core and clock.
    pub fn read_topology() -> io::Result<Vec<Cpu>> {
        let mut cpus = Vec::new();
        for entry in std::fs::read_dir("/sys/devices/system/cpu")? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(id) = name
                .to_str()
                .and_then(|n| n.strip_prefix("cpu"))
                .and_then(|n| n.parse::<usize>().ok())
            else {
                continue; // cpufreq, cpuidle, online, ...
            };
            let dir = entry.path();
            let read = |rel: &str| std::fs::read_to_string(Path::new(&dir).join(rel)).ok();
            let siblings = read("topology/thread_siblings_list")
                .and_then(|s| parse_cpu_list(&s))
                .unwrap_or_else(|| vec![id]);
            let max_khz = read("cpufreq/cpuinfo_max_freq")
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(0);
            cpus.push(Cpu { id, siblings, max_khz });
        }
        cpus.sort_by_key(|c| c.id);
        Ok(cpus)
    }

    /// The CPUs this process may run on, after `taskset`, cgroups and
    /// offline CPUs are taken into account.
    pub fn allowed_cpus() -> io::Result<Vec<usize>> {
        // SAFETY: a zeroed cpu_set_t is a valid empty set, and the kernel
        // writes at most size_of::<cpu_set_t>() bytes into it.
        unsafe {
            let mut set: libc::cpu_set_t = std::mem::zeroed();
            if libc::sched_getaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &mut set) != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok((0..libc::CPU_SETSIZE as usize).filter(|&c| libc::CPU_ISSET(c, &set)).collect())
        }
    }

    /// Pin the calling thread — and anything it later starts — to one CPU.
    ///
    /// Runs between fork and exec for a subprocess bot, so it must not
    /// allocate or take a lock: it is one system call on a stack value.
    pub fn pin_current(cpu: usize) -> io::Result<()> {
        // SAFETY: as above; CPU_SET only writes inside the set it is given,
        // and cpu is checked against the set's size first.
        unsafe {
            if cpu >= libc::CPU_SETSIZE as usize {
                return Err(io::Error::from_raw_os_error(libc::EINVAL));
            }
            let mut set: libc::cpu_set_t = std::mem::zeroed();
            libc::CPU_SET(cpu, &mut set);
            if libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &set) != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    }
}

#[cfg(not(target_os = "linux"))]
mod other {
    use super::Cpu;
    use std::io;

    fn unsupported() -> io::Error {
        io::Error::new(io::ErrorKind::Unsupported, "CPU pinning is only implemented on Linux")
    }
    pub fn read_topology() -> io::Result<Vec<Cpu>> {
        Err(unsupported())
    }
    pub fn allowed_cpus() -> io::Result<Vec<usize>> {
        Err(unsupported())
    }
    pub fn pin_current(_cpu: usize) -> io::Result<()> {
        Err(unsupported())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reference host, as measured in `PLAN.md` §B.1: an i5-14600 with
    /// six 5.2 GHz performance cores whose two threads are neighbours (cpu0
    /// and cpu1 are one core), then eight 3.9 GHz efficiency cores, cpu12-19,
    /// with one thread each.
    fn i5_14600() -> Vec<Cpu> {
        let mut cpus = Vec::new();
        for id in 0..12 {
            let first = id - id % 2;
            cpus.push(Cpu { id, siblings: vec![first, first + 1], max_khz: 5_200_000 });
        }
        for id in 12..20 {
            cpus.push(Cpu { id, siblings: vec![id], max_khz: 3_900_000 });
        }
        cpus
    }

    /// frosted-flakes, as `lscpu -e` and `/sys` report it: a Xeon W-1270,
    /// eight identical cores, and the two threads of core N are cpuN and
    /// cpuN+8.
    fn frosted_flakes() -> Vec<Cpu> {
        (0..16)
            .map(|id| Cpu { id, siblings: vec![id % 8, id % 8 + 8], max_khz: 5_000_000 })
            .collect()
    }

    fn all(cpus: &[Cpu]) -> Vec<usize> {
        cpus.iter().map(|c| c.id).collect()
    }

    #[test]
    fn parses_kernel_cpu_lists() {
        assert_eq!(parse_cpu_list("0,8\n"), Some(vec![0, 8]));
        assert_eq!(parse_cpu_list("0-3,8,10-11"), Some(vec![0, 1, 2, 3, 8, 10, 11]));
        assert_eq!(parse_cpu_list("5"), Some(vec![5]));
        assert_eq!(parse_cpu_list("3-1"), None);
        assert_eq!(parse_cpu_list("a"), None);
    }

    #[test]
    fn six_bots_on_the_reference_host_get_one_performance_core_each() {
        // PLAN.md §B.3's table: cpu0, 2, 4, 6, 8, 10 — one thread of each
        // performance core, siblings idle, nothing on an efficiency core.
        let cpus = i5_14600();
        assert_eq!(plan_for(&cpus, &all(&cpus), 6), Pinning::Pinned(vec![0, 2, 4, 6, 8, 10]));
    }

    #[test]
    fn a_seventh_bot_is_never_put_on_a_slower_core() {
        let cpus = i5_14600();
        match plan_for(&cpus, &all(&cpus), 7) {
            Pinning::Unpinned(why) => assert!(why.contains("only 6"), "{why}"),
            pinned => panic!("seven bots cannot all get a performance core: {pinned:?}"),
        }
    }

    #[test]
    fn core_zero_is_left_free_when_there_is_a_spare() {
        let cpus = i5_14600();
        assert_eq!(plan_for(&cpus, &all(&cpus), 2), Pinning::Pinned(vec![2, 4]));
        let cpus = frosted_flakes();
        assert_eq!(plan_for(&cpus, &all(&cpus), 2), Pinning::Pinned(vec![1, 2]));
        assert_eq!(plan_for(&cpus, &all(&cpus), 6), Pinning::Pinned(vec![1, 2, 3, 4, 5, 6]));
    }

    #[test]
    fn no_two_bots_ever_share_a_physical_core() {
        // On frosted-flakes cpuN and cpuN+8 are one core. A plan that only
        // looked at "even-numbered CPUs", as on the reference host, would put
        // two bots on core 0 as cpu0 and cpu8.
        let cpus = frosted_flakes();
        for seats in 1..=8 {
            let Pinning::Pinned(chosen) = plan_for(&cpus, &all(&cpus), seats) else {
                panic!("{seats} bots fit on 8 cores");
            };
            let mut cores: Vec<usize> = chosen.iter().map(|c| c % 8).collect();
            cores.dedup();
            assert_eq!(cores.len(), seats, "{seats} bots on {chosen:?}");
        }
        assert!(matches!(plan_for(&cpus, &all(&cpus), 9), Pinning::Unpinned(_)));
    }

    #[test]
    fn only_cpus_this_process_may_use_are_planned() {
        // As under `taskset -c 1,2,9,10`: two physical cores.
        let cpus = frosted_flakes();
        assert_eq!(plan_for(&cpus, &[1, 2, 9, 10], 2), Pinning::Pinned(vec![1, 2]));
        assert!(matches!(plan_for(&cpus, &[1, 2, 9, 10], 3), Pinning::Unpinned(_)));
        assert!(matches!(plan_for(&cpus, &[], 2), Pinning::Unpinned(_)));
    }

    #[test]
    fn an_unknown_clock_counts_as_one_type_of_core() {
        // Some virtual machines publish no cpufreq at all.
        let cpus: Vec<Cpu> =
            (0..4).map(|id| Cpu { id, siblings: vec![id], max_khz: 0 }).collect();
        assert_eq!(plan_for(&cpus, &all(&cpus), 3), Pinning::Pinned(vec![1, 2, 3]));
    }

    #[test]
    fn this_machine_can_be_read() {
        // Not a check of any particular layout — just that the real /sys and
        // affinity calls work wherever the tests run.
        let cpus = read_topology().expect("read /sys");
        let allowed = allowed_cpus().expect("sched_getaffinity");
        assert!(!cpus.is_empty() && !allowed.is_empty());
        assert!(allowed.iter().all(|a| cpus.iter().any(|c| c.id == *a)));
    }
}
