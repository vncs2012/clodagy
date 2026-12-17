//! Best-effort resource samples for live validation process trees on Linux.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::Instant;

// Keep polling bounded on a build that creates very large numbers of workers.
const MAX_PROCESSES: usize = 512;
const MAX_THREADS: usize = 4_096;
const MAX_PSS_PROCESSES: usize = 32;
const MAX_CHILDREN_BYTES: u64 = 8_192;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryUsage {
    /// Proportional set size in bytes.
    Pss(u64),
    /// Summed resident set size in bytes. Shared pages may be counted repeatedly.
    Rss(u64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Usage {
    /// A fully occupied logical CPU is 100%. Requires two samples.
    pub cpu_percent: Option<f64>,
    pub memory: Option<MemoryUsage>,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
struct Identity {
    pid: u32,
    started: u64,
}

#[derive(Debug, PartialEq, Eq)]
struct Stat {
    parent: u32,
    state: u8,
    started: u64,
    ticks: u64,
    rss_pages: Option<u64>,
}

impl Stat {
    fn alive(&self) -> bool {
        !matches!(self.state, b'Z' | b'X' | b'x')
    }
}

#[derive(Default)]
struct RootHistory {
    started: Option<u64>,
    previous: Option<Snapshot>,
}

struct Snapshot {
    time: Instant,
    boot_ticks: Option<u64>,
    ticks: HashMap<Identity, u64>,
}

pub struct Sampler {
    roots: HashMap<u32, RootHistory>,
    ticks_per_second: Option<u64>,
    page_bytes: Option<u64>,
}

impl Default for Sampler {
    fn default() -> Self {
        Self {
            roots: HashMap::new(),
            ticks_per_second: sysconf(libc::_SC_CLK_TCK),
            page_bytes: sysconf(libc::_SC_PAGESIZE),
        }
    }
}

impl Sampler {
    /// Drop the baseline and process identity when a new validation takes this PID.
    pub fn forget(&mut self, pid: u32) {
        self.roots.remove(&pid);
    }

    /// Sample only the requested roots. Keep a sampler between polls to compute CPU deltas.
    pub fn sample(&mut self, pids: &[u32]) -> HashMap<u32, Usage> {
        let requested: HashSet<_> = pids.iter().copied().collect();
        self.roots.retain(|pid, _| requested.contains(pid));
        requested
            .into_iter()
            .filter_map(|pid| self.sample_root(pid).map(|usage| (pid, usage)))
            .collect()
    }

    fn sample_root(&mut self, pid: u32) -> Option<Usage> {
        let history = self.roots.entry(pid).or_default();
        let previous = history.previous.take();
        let time = Instant::now();
        let boot_ticks = self.ticks_per_second.and_then(boot_ticks);
        // An open proc directory keeps these reads tied to the original PID even
        // if the kernel reuses the number between reading stat and walking the tree.
        let directory = File::open(format!("/proc/{pid}")).ok()?;
        let path = proc_path(&directory);
        let stat = read_stat(&path).ok()?;
        if !stat.alive() || *history.started.get_or_insert(stat.started) != stat.started {
            return None;
        }
        let (ticks, memory) = snapshot_tree(pid, &path, stat, self.page_bytes).ok()?;
        let current = Snapshot {
            time,
            boot_ticks,
            ticks,
        };
        let cpu_percent =
            previous
                .as_ref()
                .zip(self.ticks_per_second)
                .and_then(|(previous, rate)| {
                    let elapsed = current.time.checked_duration_since(previous.time)?;
                    (!elapsed.is_zero()).then(|| {
                        cpu_delta(previous, &current) as f64 / rate as f64 / elapsed.as_secs_f64()
                            * 100.0
                    })
                });
        history.previous = Some(current);
        Some(Usage {
            cpu_percent,
            memory,
        })
    }
}

fn sysconf(name: libc::c_int) -> Option<u64> {
    // These sysconf queries take no pointer and report errors as negative values.
    let value = unsafe { libc::sysconf(name) };
    (value > 0).then_some(value as u64)
}

fn boot_ticks(rate: u64) -> Option<u64> {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // CLOCK_BOOTTIME is also the basis for starttime in proc stat.
    if unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut time) } != 0 {
        return None;
    }
    let seconds = u64::try_from(time.tv_sec).ok()?;
    let nanos = u64::try_from(time.tv_nsec).ok()?;
    seconds
        .checked_mul(rate)?
        .checked_add(nanos.checked_mul(rate)? / 1_000_000_000)
}

fn cpu_delta(previous: &Snapshot, current: &Snapshot) -> u64 {
    current
        .ticks
        .iter()
        .map(|(identity, &ticks)| match previous.ticks.get(identity) {
            Some(&baseline) => ticks.saturating_sub(baseline),
            // A previously unseen process can contribute its lifetime ticks only
            // if it definitely started after the previous poll.
            None if previous
                .boot_ticks
                .is_some_and(|previous| identity.started > previous) =>
            {
                ticks
            }
            None => 0,
        })
        .sum()
}

fn proc_path(directory: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd()))
}

fn read_stat(path: &Path) -> io::Result<Stat> {
    parse_stat(&fs::read(path.join("stat"))?).ok_or(io::ErrorKind::InvalidData.into())
}

fn parse_stat(bytes: &[u8]) -> Option<Stat> {
    // The comm field may contain parentheses, whitespace, and non-UTF-8 bytes.
    let end = bytes.iter().rposition(|&byte| byte == b')')?;
    let mut fields = std::str::from_utf8(bytes.get(end + 1..)?)
        .ok()?
        .split_ascii_whitespace();
    let state = *fields.next()?.as_bytes().first()?;
    let parent = fields.next()?.parse().ok()?;
    let user: u64 = fields.nth(9)?.parse().ok()?;
    let system = fields.next()?.parse().ok()?;
    let started = fields.nth(6)?.parse().ok()?;
    let rss_pages = fields.nth(1).and_then(|pages| pages.parse().ok());
    Some(Stat {
        parent,
        state,
        started,
        ticks: user.checked_add(system)?,
        rss_pages,
    })
}

fn pss_bytes(rollup: &str) -> Option<u64> {
    let pss = rollup.lines().find_map(|line| line.strip_prefix("Pss:"))?;
    let mut fields = pss.split_ascii_whitespace();
    let kib = fields.next()?.parse::<u64>().ok()?;
    if fields.next()? != "kB" {
        return None;
    }
    kib.checked_mul(1_024)
}

#[derive(Default)]
struct Tree {
    pending: Vec<(u32, Identity)>,
    discovered: HashSet<(u32, Identity)>,
    ticks: HashMap<Identity, u64>,
    threads: usize,
    pss: Option<u64>,
    rss: Option<u64>,
}

impl Tree {
    fn visit(
        &mut self,
        pid: u32,
        stat: Stat,
        path: &Path,
        page_bytes: Option<u64>,
    ) -> io::Result<()> {
        let identity = Identity {
            pid,
            started: stat.started,
        };
        if self.ticks.contains_key(&identity) {
            return Ok(());
        }
        for task in fs::read_dir(path.join("task"))? {
            let task = task?.path();
            self.threads += 1;
            if self.threads > MAX_THREADS {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let children = match read_children(&task) {
                Ok(children) => children,
                Err(err) if gone(&err) && !task.exists() => continue,
                Err(err) => return Err(err),
            };
            for child in children.split_ascii_whitespace() {
                let child = child.parse().map_err(|_| io::ErrorKind::InvalidData)?;
                if self.discovered.insert((child, identity)) {
                    if self.discovered.len() >= MAX_PROCESSES {
                        return Err(io::ErrorKind::InvalidData.into());
                    }
                    self.pending.push((child, identity));
                }
            }
        }
        self.ticks.insert(identity, stat.ticks);
        self.rss = self
            .rss
            .zip(stat.rss_pages.zip(page_bytes))
            .and_then(|(total, (pages, size))| total.checked_add(pages.checked_mul(size)?));
        self.pss = self.pss.and_then(|total| {
            if self.ticks.len() > MAX_PSS_PROCESSES {
                return None;
            }
            let rollup = fs::read_to_string(path.join("smaps_rollup")).ok()?;
            total.checked_add(pss_bytes(&rollup)?)
        });
        Ok(())
    }
}

fn read_children(task: &Path) -> io::Result<String> {
    let mut children = String::new();
    File::open(task.join("children"))?
        .take(MAX_CHILDREN_BYTES)
        .read_to_string(&mut children)?;
    if children.len() as u64 == MAX_CHILDREN_BYTES {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(children)
}

fn gone(err: &io::Error) -> bool {
    err.kind() == io::ErrorKind::NotFound || err.raw_os_error() == Some(libc::ESRCH)
}

fn snapshot_tree(
    pid: u32,
    root: &Path,
    stat: Stat,
    page_bytes: Option<u64>,
) -> io::Result<(HashMap<Identity, u64>, Option<MemoryUsage>)> {
    let started = stat.started;
    let mut tree = Tree {
        pss: Some(0),
        rss: Some(0),
        ..Tree::default()
    };
    tree.visit(pid, stat, root, page_bytes)?;
    while let Some((child, parent)) = tree.pending.pop() {
        let directory = match File::open(format!("/proc/{child}")) {
            Ok(directory) => directory,
            Err(err) if gone(&err) => continue,
            Err(err) => return Err(err),
        };
        let path = proc_path(&directory);
        let stat = match read_stat(&path) {
            Ok(stat) => stat,
            Err(err) if gone(&err) => continue,
            Err(err) => return Err(err),
        };
        if child != pid
            && stat.alive()
            && stat.parent == parent.pid
            && stat.started >= parent.started
            && let Err(err) = tree.visit(child, stat, &path, page_bytes)
            // A task or process may exit between stat and enumeration.
            && (!gone(&err) || read_stat(&path).is_ok_and(|stat| stat.alive()))
        {
            return Err(err);
        }
    }
    let stat = read_stat(root)?;
    if !stat.alive() || stat.started != started {
        return Err(io::ErrorKind::NotFound.into());
    }
    let memory = tree
        .pss
        .map(MemoryUsage::Pss)
        .or(tree.rss.map(MemoryUsage::Rss));
    Ok((tree.ticks, memory))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_skips_command_with_parentheses_newline_and_invalid_utf8() {
        let stat = b"195 (name) with (spaces) and invalid \xff\n) R 12 3 4 5 6 7 8 9 10 11 120 31 14 15 16 17 18 19 200 21 818";
        assert_eq!(
            parse_stat(stat),
            Some(Stat {
                parent: 12,
                state: b'R',
                started: 200,
                ticks: 151,
                rss_pages: Some(818),
            })
        );
        assert_eq!(parse_stat(b"195 (too short) R 12"), None);
    }

    #[test]
    fn rollup_reads_only_total_pss_and_converts_units() {
        let rollup = "Rss:   4096 kB\nPss:   1234 kB\nPss_Anon: 1000 kB\n";
        assert_eq!(pss_bytes(rollup), Some(1234 * 1024));
        assert_eq!(pss_bytes("Pss_Anon: 1000 kB\n"), None);
        assert_eq!(pss_bytes("Pss:   1234 MB\n"), None);
    }

    #[test]
    fn cpu_delta_ignores_old_unseen_processes_and_respects_pid_reuse() {
        let keep = Identity {
            pid: 12,
            started: 10,
        };
        let gone = Identity {
            pid: 13,
            started: 20,
        };
        let reused = Identity {
            pid: 13,
            started: 150,
        };
        let old_unseen = Identity {
            pid: 14,
            started: 80,
        };
        let time = Instant::now();
        let previous = Snapshot {
            time,
            boot_ticks: Some(100),
            ticks: HashMap::from([(keep, 30), (gone, 90)]),
        };
        let current = Snapshot {
            time,
            boot_ticks: Some(200),
            ticks: HashMap::from([(keep, 65), (reused, 21), (old_unseen, 45)]),
        };
        assert_eq!(cpu_delta(&previous, &current), 35 + 21);
    }

    #[test]
    fn samples_child_started_by_a_non_leader_thread() {
        std::thread::spawn(|| {
            let pid = std::process::id();
            let mut child = std::process::Command::new("/bin/sleep")
                .arg("30")
                .spawn()
                .unwrap();
            let child_pid = child.id();
            let mut sampler = Sampler::default();
            let usages = sampler.sample(&[pid, child_pid]);
            let tracked = sampler
                .roots
                .get(&pid)
                .and_then(|root| root.previous.as_ref());
            let contains_child = tracked.is_some_and(|snapshot| {
                snapshot
                    .ticks
                    .keys()
                    .any(|identity| identity.pid == child_pid)
            });
            child.kill().unwrap();
            child.wait().unwrap();

            assert!(contains_child);
            assert_eq!(usages[&pid].cpu_percent, None);
            assert!(usages[&pid].memory.is_some());
            assert!(!sampler.sample(&[pid, child_pid]).contains_key(&child_pid));
            sampler.forget(pid);
            assert_eq!(sampler.sample(&[pid])[&pid].cpu_percent, None);
        })
        .join()
        .unwrap();
    }
}
