//! What the system monitor reads: CPU, memory, network, temperature from
//! /proc and /sys, and the processes of this user (with their share of the
//! CPU since the last look).

use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;

/// Memory and swap, in KiB.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Memory {
    pub total: u64,
    pub used: u64,
    pub swap_total: u64,
    pub swap_used: u64,
}

pub fn parse_memory(meminfo: &str) -> Option<Memory> {
    let field = |name: &str| -> Option<u64> { meminfo.lines().find(|l| l.starts_with(name))?.split_whitespace().nth(1)?.parse().ok() };
    let total = field("MemTotal:")?;
    let avail = field("MemAvailable:")?;
    let swap_total = field("SwapTotal:").unwrap_or(0);
    let swap_free = field("SwapFree:").unwrap_or(0);
    Some(Memory { total, used: total.saturating_sub(avail), swap_total, swap_used: swap_total.saturating_sub(swap_free) })
}

pub fn memory() -> Option<Memory> {
    parse_memory(&std::fs::read_to_string("/proc/meminfo").ok()?)
}

/// Bytes received and sent by every network interface but the loopback.
pub fn parse_net(dev: &str) -> (u64, u64) {
    let mut rx = 0;
    let mut tx = 0;
    for line in dev.lines().skip(2) {
        let Some((name, rest)) = line.split_once(':') else { continue };
        if name.trim() == "lo" {
            continue;
        }
        let v: Vec<u64> = rest.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        if v.len() >= 9 {
            rx += v[0];
            tx += v[8];
        }
    }
    (rx, tx)
}

pub fn net_bytes() -> (u64, u64) {
    parse_net(&std::fs::read_to_string("/proc/net/dev").unwrap_or_default())
}

/// The CPU temperature in °C, from the sensor the processor's driver gives.
pub fn cpu_temp() -> Option<f32> {
    let dir = std::fs::read_dir("/sys/class/hwmon").ok()?;
    let mut fallback = None;
    for e in dir.flatten() {
        let name = std::fs::read_to_string(e.path().join("name")).unwrap_or_default();
        let read = || -> Option<f32> { Some(std::fs::read_to_string(e.path().join("temp1_input")).ok()?.trim().parse::<f32>().ok()? / 1000.0) };
        match name.trim() {
            "k10temp" | "coretemp" | "zenpower" | "cpu_thermal" => {
                if let Some(t) = read() {
                    return Some(t);
                }
            }
            "acpitz" => fallback = fallback.or_else(read),
            _ => {}
        }
    }
    fallback
}

/// How many logical processors there are.
pub fn cpu_count() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1)
}

/// The processor's name ("AMD Ryzen 7 5800H with Radeon Graphics").
pub fn cpu_model() -> String {
    std::fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|t| t.lines().find(|l| l.starts_with("model name")).and_then(|l| l.split_once(':')).map(|(_, v)| v.trim().to_string()))
        .unwrap_or_else(|| "Processor".into())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Process {
    pub pid: u32,
    pub name: String,
    /// Share of the whole machine since the last look, in percent.
    pub cpu: f32,
    /// Resident memory in KiB.
    pub mem: u64,
}

/// `(name, utime + stime)` from /proc/<pid>/stat (the name may hold spaces
/// and brackets, so it is cut at the last ')').
pub fn parse_stat(stat: &str) -> Option<(String, u64)> {
    let open = stat.find('(')?;
    let close = stat.rfind(')')?;
    let name = stat[open + 1..close].to_string();
    let rest: Vec<&str> = stat[close + 1..].split_whitespace().collect();
    // After the name: state is field 3, utime 14 and stime 15.
    let utime: u64 = rest.get(11)?.parse().ok()?;
    let stime: u64 = rest.get(12)?.parse().ok()?;
    Some((name, utime + stime))
}

/// The kernel cuts names at 15 letters: take the program's own from its
/// command line then, and tell advina's parts apart ("advina bar").
pub fn full_name(comm: &str, cmdline: &[u8]) -> String {
    let args: Vec<String> = cmdline.split(|b| *b == 0).filter(|a| !a.is_empty()).map(|a| String::from_utf8_lossy(a).to_string()).collect();
    let Some(first) = args.first() else { return comm.to_string() };
    let base = first.rsplit('/').next().unwrap_or(first).to_string();
    if base == "advina" {
        return match args.get(1) {
            Some(part) => format!("advina {part}"),
            None => "advina bar".into(),
        };
    }
    if comm.len() >= 15 && base.starts_with(comm) {
        base
    } else {
        comm.to_string()
    }
}

/// Reads the processes, keeping CPU times between looks.
#[derive(Default)]
pub struct Sampler {
    last: HashMap<u32, u64>,
    last_total: u64,
}

impl Sampler {
    /// This user's processes now (all of them when `all`).
    pub fn processes(&mut self, all: bool) -> Vec<Process> {
        let total = crate::widgetdata::cpu_sample().map(|(_, t)| t).unwrap_or(0);
        let dt = total.saturating_sub(self.last_total) as f32;
        let me = std::fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(u32::MAX);
        let page_kib = (unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) / 1024) as u64;
        let mut now = HashMap::new();
        let mut out = Vec::new();
        let Ok(dir) = std::fs::read_dir("/proc") else { return out };
        for e in dir.flatten() {
            let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
            if !all && e.metadata().map(|m| m.uid()).ok() != Some(me) {
                continue;
            }
            let Some((name, ticks)) = std::fs::read_to_string(e.path().join("stat")).ok().and_then(|s| parse_stat(&s)) else { continue };
            let rss_pages: u64 = std::fs::read_to_string(e.path().join("statm")).ok().and_then(|s| s.split_whitespace().nth(1)?.parse().ok()).unwrap_or(0);
            // Kernel threads have no memory of their own: not something to end.
            if rss_pages == 0 {
                continue;
            }
            let cpu = match self.last.get(&pid) {
                Some(&before) if dt > 0.0 => (ticks.saturating_sub(before) as f32 / dt * 100.0).clamp(0.0, 100.0),
                _ => 0.0,
            };
            now.insert(pid, ticks);
            let name = full_name(&name, &std::fs::read(e.path().join("cmdline")).unwrap_or_default());
            out.push(Process { pid, name, cpu, mem: rss_pages * page_kib });
        }
        self.last = now;
        self.last_total = total;
        out
    }
}

/// Asks a process to end (TERM), or makes it (KILL).
pub fn end(pid: u32, force: bool) -> Result<(), String> {
    let sig = if force { libc::SIGKILL } else { libc::SIGTERM };
    if unsafe { libc::kill(pid as libc::pid_t, sig) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error().to_string())
    }
}

/// "1.5 GB", "320 MB" from KiB.
pub fn size(kib: u64) -> String {
    let mb = kib as f64 / 1024.0;
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else {
        format!("{:.0} MB", mb)
    }
}

/// "1.2 MB/s", "35 KB/s" from bytes per second.
pub fn rate(bps: f64) -> String {
    if bps >= 1024.0 * 1024.0 {
        format!("{:.1} MB/s", bps / 1024.0 / 1024.0)
    } else {
        format!("{:.0} KB/s", bps / 1024.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_and_swap() {
        let m = parse_memory("MemTotal: 16000000 kB\nMemFree: 1 kB\nMemAvailable: 6000000 kB\nSwapTotal: 4000000 kB\nSwapFree: 3000000 kB\n").unwrap();
        assert_eq!(m, Memory { total: 16000000, used: 10000000, swap_total: 4000000, swap_used: 1000000 });
    }

    #[test]
    fn network_leaves_out_loopback() {
        let dev = "Inter-|   Receive\n face |bytes\n    lo: 500 5 0 0 0 0 0 0 500 5 0 0 0 0 0 0\n  wlan0: 1000 10 0 0 0 0 0 0 200 3 0 0 0 0 0 0\n";
        assert_eq!(parse_net(dev), (1000, 200));
    }

    #[test]
    fn stat_with_odd_names() {
        let s = "1234 (Web Content (x)) S 1 1234 1234 0 -1 4194560 100 0 0 0 250 50 0 0 20 0 30 0 100 0 0";
        assert_eq!(parse_stat(s), Some(("Web Content (x)".into(), 300)));
    }

    #[test]
    fn names_are_whole() {
        assert_eq!(full_name("advina", b"/usr/local/bin/advina\0widgets\0"), "advina widgets");
        assert_eq!(full_name("advina-composit", b"/usr/local/bin/advina-compositor\0"), "advina-compositor");
        assert_eq!(full_name("Web Content", b"/usr/lib/firefox/firefox\0-contentproc\0"), "Web Content");
        assert_eq!(full_name("kworker", b""), "kworker");
    }

    #[test]
    fn sizes_and_rates() {
        assert_eq!(size(512 * 1024), "512 MB");
        assert_eq!(size(3 * 1024 * 1024 / 2), "1.5 GB");
        assert_eq!(rate(2048.0), "2 KB/s");
        assert_eq!(rate(3.0 * 1024.0 * 1024.0), "3.0 MB/s");
    }

    #[test]
    fn this_process_is_listed() {
        let mut s = Sampler::default();
        let me = std::process::id();
        assert!(s.processes(false).iter().any(|p| p.pid == me));
    }
}
