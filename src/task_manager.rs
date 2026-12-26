use std::cmp::Ordering;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering as AtomicOrdering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::SystemInformation::{
    GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, GetSystemTimes, OpenProcess, TerminateProcess,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};

/// Live system telemetry sample.
#[derive(Debug, Clone, Default)]
pub struct SystemMetrics {
    pub cpu_percent: f32,
    pub ram_used_bytes: u64,
    pub ram_total_bytes: u64,
    pub ram_percent: f32,
    pub pagefile_used_bytes: u64,
    pub pagefile_total_bytes: u64,
    pub battery_percent: Option<u8>,
    pub battery_charging: bool,
    pub on_ac_power: bool,
    pub process_count: usize,
    pub thread_count: u32,
    pub uptime_secs: u64,
}

/// Snapshot of a single running Windows process.
#[derive(Debug, Clone)]
pub struct ProcessInfo {
    pub pid: u32,
    pub parent_pid: u32,
    pub name: String,
    pub memory_bytes: u64,
    pub private_bytes: u64,
    pub thread_count: u32,
    pub cpu_percent: f32,
}

/// Sort column for the process table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessSortBy {
    Name,
    Pid,
    Memory,
    Cpu,
    Threads,
}

/// Immutable telemetry frame returned by [`TaskMonitor::latest`].
#[derive(Debug, Clone, Default)]
pub struct TaskSnapshot {
    pub metrics: SystemMetrics,
    pub processes: Vec<ProcessInfo>,
    pub cpu_history: Vec<f32>,
    pub ram_history: Vec<f32>,
}

/// Fixed-capacity rolling ring buffer for sparkline telemetry.
#[derive(Debug, Clone)]
pub struct HistoryRing {
    buf: VecDeque<f32>,
    capacity: usize,
}

impl HistoryRing {
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            buf: VecDeque::with_capacity(cap),
            capacity: cap,
        }
    }

    pub fn push(&mut self, value: f32) {
        if self.buf.len() >= self.capacity {
            self.buf.pop_front();
        }
        self.buf.push_back(value.clamp(0.0_f32, 100.0_f32));
    }

    pub fn as_vec(&self) -> Vec<f32> {
        self.buf.iter().copied().collect()
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub fn latest(&self) -> f32 {
        self.buf.back().copied().unwrap_or(0.0_f32)
    }
}

#[derive(Debug, Clone, Copy)]
struct CpuTimesRaw {
    idle: u64,
    kernel: u64,
    user: u64,
}

impl CpuTimesRaw {
    fn total(self) -> u64 {
        self.kernel.saturating_add(self.user)
    }

    fn busy_percent_since(self, prev: CpuTimesRaw) -> f32 {
        let d_idle = self.idle.saturating_sub(prev.idle);
        let d_total = self.total().saturating_sub(prev.total());
        if d_total == 0 {
            return 0.0_f32;
        }
        let d_busy = d_total.saturating_sub(d_idle);
        ((d_busy as f64 / d_total as f64) * 100.0).clamp(0.0, 100.0) as f32
    }
}

#[inline]
fn filetime_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

fn read_system_cpu_times() -> Option<CpuTimesRaw> {
    let mut idle = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let mut kernel = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let mut user = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    // SAFETY: valid pointers to local FILETIME structs.
    let ok = unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) };
    if ok == 0 {
        None
    } else {
        Some(CpuTimesRaw {
            idle: filetime_to_u64(idle),
            kernel: filetime_to_u64(kernel),
            user: filetime_to_u64(user),
        })
    }
}

fn read_memory_status() -> (u64, u64, f32, u64, u64) {
    let mut ms: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    ms.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: dwLength initialized to struct size.
    if unsafe { GlobalMemoryStatusEx(&mut ms) } == 0 {
        return (0, 0, 0.0_f32, 0, 0);
    }
    let ram_total = ms.ullTotalPhys;
    let ram_used = ram_total.saturating_sub(ms.ullAvailPhys);
    let ram_pct = if ram_total == 0 {
        0.0_f32
    } else {
        ((ram_used as f64 / ram_total as f64) * 100.0).clamp(0.0, 100.0) as f32
    };
    let pf_total = ms.ullTotalPageFile;
    let pf_used = pf_total.saturating_sub(ms.ullAvailPageFile);
    (ram_used, ram_total, ram_pct, pf_used, pf_total)
}

fn read_power_status() -> (Option<u8>, bool, bool) {
    let mut sps: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    // SAFETY: valid pointer to local SYSTEM_POWER_STATUS.
    if unsafe { GetSystemPowerStatus(&mut sps) } == 0 {
        return (None, false, false);
    }
    let no_battery = (sps.BatteryFlag & 128) != 0;
    let charging = (sps.BatteryFlag & 8) != 0;
    let on_ac = sps.ACLineStatus == 1;
    let pct = if no_battery || sps.BatteryLifePercent == 255 {
        None
    } else {
        Some(sps.BatteryLifePercent.min(100))
    };
    (pct, charging, on_ac)
}

fn query_process_mem_and_cpu_time(pid: u32) -> (u64, u64, Option<u64>) {
    if pid == 0 {
        return (0, 0, None);
    }
    // SAFETY: standard Win32 process handle open with limited info rights.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return (0, 0, None);
    }

    let mut pmc: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
    pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    let (ws, priv_b) = if unsafe {
        K32GetProcessMemoryInfo(handle, &mut pmc, std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32)
    } != 0
    {
        (pmc.WorkingSetSize as u64, pmc.PagefileUsage as u64)
    } else {
        (0, 0)
    };

    let mut creation = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let mut exit = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let mut kernel = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let mut user = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let cpu_time = if unsafe { GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) } != 0 {
        Some(filetime_to_u64(kernel).saturating_add(filetime_to_u64(user)))
    } else {
        None
    };

    unsafe {
        CloseHandle(handle);
    }
    (ws, priv_b, cpu_time)
}

fn enumerate_processes(
    prev_proc_times: Option<&HashMap<u32, u64>>,
    sys_total_delta: u64,
) -> (Vec<ProcessInfo>, HashMap<u32, u64>, u32) {
    let mut procs = Vec::new();
    let mut new_times = HashMap::new();
    let mut total_threads: u32 = 0;

    // SAFETY: Toolhelp32 snapshot of running processes.
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE || snap.is_null() {
        return (procs, new_times, 0);
    }

    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;

    if unsafe { Process32FirstW(snap, &mut entry) } != 0 {
        loop {
            let pid = entry.th32ProcessID;
            let parent_pid = entry.th32ParentProcessID;
            let threads = entry.cntThreads;
            total_threads = total_threads.saturating_add(threads);

            let nul_pos = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            let raw_name = String::from_utf16_lossy(&entry.szExeFile[..nul_pos]);
            let name = if pid == 0 && raw_name.is_empty() {
                "System Idle Process".to_string()
            } else {
                raw_name
            };

            let (memory_bytes, private_bytes, cpu_time_opt) = query_process_mem_and_cpu_time(pid);
            let mut cpu_percent = 0.0_f32;
            if let Some(curr_t) = cpu_time_opt {
                new_times.insert(pid, curr_t);
                if sys_total_delta > 0 {
                    if let Some(prev_map) = prev_proc_times {
                        if let Some(&prev_t) = prev_map.get(&pid) {
                            let d = curr_t.saturating_sub(prev_t);
                            cpu_percent = ((d as f64 / sys_total_delta as f64) * 100.0)
                                .clamp(0.0, 100.0) as f32;
                        }
                    }
                }
            }

            procs.push(ProcessInfo {
                pid,
                parent_pid,
                name,
                memory_bytes,
                private_bytes,
                thread_count: threads,
                cpu_percent,
            });

            if unsafe { Process32NextW(snap, &mut entry) } == 0 {
                break;
            }
        }
    }

    unsafe {
        CloseHandle(snap);
    }
    (procs, new_times, total_threads)
}

/// One-shot snapshot of system CPU/RAM/power metrics.
/// Note: CPU% needs two samples separated in time; this waits ~100ms for a real reading.
pub fn sample_system_metrics_once() -> SystemMetrics {
    let t0 = read_system_cpu_times();
    std::thread::sleep(Duration::from_millis(100));
    let t1 = read_system_cpu_times();
    let cpu_percent = match (t0, t1) {
        (Some(a), Some(b)) => b.busy_percent_since(a),
        _ => 0.0_f32,
    };
    let (ram_used_bytes, ram_total_bytes, ram_percent, pagefile_used_bytes, pagefile_total_bytes) =
        read_memory_status();
    let (battery_percent, battery_charging, on_ac_power) = read_power_status();
    let (procs, _, thread_count) = enumerate_processes(None, 0);
    let uptime_secs = unsafe { GetTickCount64() } / 1000;

    SystemMetrics {
        cpu_percent,
        ram_used_bytes,
        ram_total_bytes,
        ram_percent,
        pagefile_used_bytes,
        pagefile_total_bytes,
        battery_percent,
        battery_charging,
        on_ac_power,
        process_count: procs.len(),
        thread_count,
        uptime_secs,
    }
}

/// One-shot list of running processes (sorted by memory descending by default).
pub fn list_processes_once() -> Vec<ProcessInfo> {
    let (mut procs, _, _) = enumerate_processes(None, 0);
    sort_processes(&mut procs, ProcessSortBy::Memory, false);
    procs
}

/// Sort a process slice in place.
pub fn sort_processes(procs: &mut [ProcessInfo], by: ProcessSortBy, ascending: bool) {
    procs.sort_unstable_by(|a, b| {
        let ord = match by {
            ProcessSortBy::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            ProcessSortBy::Pid => a.pid.cmp(&b.pid),
            ProcessSortBy::Memory => a.memory_bytes.cmp(&b.memory_bytes),
            ProcessSortBy::Cpu => a
                .cpu_percent
                .partial_cmp(&b.cpu_percent)
                .unwrap_or(Ordering::Equal),
            ProcessSortBy::Threads => a.thread_count.cmp(&b.thread_count),
        };
        let ord = if ord == Ordering::Equal {
            a.pid.cmp(&b.pid)
        } else {
            ord
        };
        if ascending {
            ord
        } else {
            ord.reverse()
        }
    });
}

/// Terminate a Windows process by PID. Refuses PID 0 (Idle) and PID 4 (System).
pub fn kill_process(pid: u32) -> Result<(), String> {
    if pid == 0 || pid == 4 {
        return Err(format!("Refusing to terminate protected system PID {pid}"));
    }
    if pid == std::process::id() {
        return Err("Refusing to terminate self process".to_string());
    }
    // SAFETY: OpenProcess with PROCESS_TERMINATE right and immediate CloseHandle.
    let handle = unsafe { OpenProcess(PROCESS_TERMINATE, 0, pid) };
    if handle.is_null() {
        let err = std::io::Error::last_os_error();
        return Err(format!("OpenProcess failed for PID {pid}: {err}"));
    }
    let ok = unsafe { TerminateProcess(handle, 1) };
    let err = if ok == 0 {
        Some(std::io::Error::last_os_error())
    } else {
        None
    };
    unsafe {
        CloseHandle(handle);
    }
    match err {
        None => Ok(()),
        Some(e) => Err(format!("TerminateProcess failed for PID {pid}: {e}")),
    }
}

struct WakeState {
    stop: bool,
    refresh: bool,
}

/// Background telemetry monitor with rolling CPU/RAM history ring buffers.
pub struct TaskMonitor {
    snapshot: Arc<Mutex<TaskSnapshot>>,
    interval_ms: Arc<AtomicU64>,
    paused: Arc<AtomicBool>,
    wake: Arc<(Mutex<WakeState>, Condvar)>,
}

impl Default for TaskMonitor {
    fn default() -> Self {
        Self::new(1000, 90)
    }
}

impl TaskMonitor {
    /// Spawns the background sampler thread.
    pub fn new(interval_ms: u64, history_capacity: usize) -> Self {
        let snapshot = Arc::new(Mutex::new(TaskSnapshot::default()));
        let interval = Arc::new(AtomicU64::new(interval_ms.clamp(250, 10_000)));
        let paused = Arc::new(AtomicBool::new(false));
        let wake = Arc::new((
            Mutex::new(WakeState {
                stop: false,
                refresh: false,
            }),
            Condvar::new(),
        ));

        let snap_bg = Arc::clone(&snapshot);
        let interval_bg = Arc::clone(&interval);
        let paused_bg = Arc::clone(&paused);
        let wake_bg = Arc::clone(&wake);

        std::thread::Builder::new()
            .name("rg-task-monitor".to_string())
            .spawn(move || {
                let mut cpu_hist = HistoryRing::new(history_capacity);
                let mut ram_hist = HistoryRing::new(history_capacity);
                let mut prev_cpu = read_system_cpu_times();
                let (init_procs, mut prev_proc_times, init_threads) = enumerate_processes(None, 0);
                let (ram_used, ram_total, ram_pct, pf_used, pf_total) = read_memory_status();
                let (bat_pct, bat_chg, on_ac) = read_power_status();
                ram_hist.push(ram_pct);
                cpu_hist.push(0.0_f32);

                if let Ok(mut guard) = snap_bg.lock() {
                    let mut procs = init_procs;
                    sort_processes(&mut procs, ProcessSortBy::Memory, false);
                    guard.metrics = SystemMetrics {
                        cpu_percent: 0.0_f32,
                        ram_used_bytes: ram_used,
                        ram_total_bytes: ram_total,
                        ram_percent: ram_pct,
                        pagefile_used_bytes: pf_used,
                        pagefile_total_bytes: pf_total,
                        battery_percent: bat_pct,
                        battery_charging: bat_chg,
                        on_ac_power: on_ac,
                        process_count: procs.len(),
                        thread_count: init_threads,
                        uptime_secs: unsafe { GetTickCount64() } / 1000,
                    };
                    guard.processes = procs;
                    guard.cpu_history = cpu_hist.as_vec();
                    guard.ram_history = ram_hist.as_vec();
                }

                // Short initial warmup sample so CPU% becomes real almost immediately.
                let mut last_tick = Instant::now();
                let mut first_warmup = true;

                loop {
                    let wait_ms = if first_warmup {
                        first_warmup = false;
                        220
                    } else {
                        interval_bg.load(AtomicOrdering::Relaxed).clamp(250, 10_000)
                    };

                    let (lock, cvar) = &*wake_bg;
                    let mut should_stop = false;
                    let mut forced_refresh = false;
                    if let Ok(guard) = lock.lock() {
                        if guard.stop {
                            should_stop = true;
                        } else if guard.refresh {
                            forced_refresh = true;
                        } else {
                            let (mut g, _) = cvar
                                .wait_timeout(guard, Duration::from_millis(wait_ms))
                                .unwrap_or_else(|e| e.into_inner());
                            should_stop = g.stop;
                            if g.refresh {
                                forced_refresh = true;
                                g.refresh = false;
                            }
                        }
                    }
                    if should_stop {
                        break;
                    }
                    if forced_refresh {
                        if let Ok(mut g) = lock.lock() {
                            g.refresh = false;
                        }
                    }

                    if paused_bg.load(AtomicOrdering::Relaxed) && !forced_refresh {
                        continue;
                    }

                    let curr_cpu = read_system_cpu_times();
                    let (cpu_pct, sys_total_delta) = match (prev_cpu, curr_cpu) {
                        (Some(p), Some(c)) => {
                            (c.busy_percent_since(p), c.total().saturating_sub(p.total()))
                        }
                        _ => (0.0_f32, 0),
                    };
                    prev_cpu = curr_cpu;
                    let _elapsed = last_tick.elapsed();
                    last_tick = Instant::now();

                    let (ram_used, ram_total, ram_pct, pf_used, pf_total) = read_memory_status();
                    let (bat_pct, bat_chg, on_ac) = read_power_status();
                    let (mut procs, new_proc_times, thread_count) =
                        enumerate_processes(Some(&prev_proc_times), sys_total_delta);
                    prev_proc_times = new_proc_times;
                    sort_processes(&mut procs, ProcessSortBy::Memory, false);

                    cpu_hist.push(cpu_pct);
                    ram_hist.push(ram_pct);

                    if let Ok(mut guard) = snap_bg.lock() {
                        guard.metrics = SystemMetrics {
                            cpu_percent: cpu_pct,
                            ram_used_bytes: ram_used,
                            ram_total_bytes: ram_total,
                            ram_percent: ram_pct,
                            pagefile_used_bytes: pf_used,
                            pagefile_total_bytes: pf_total,
                            battery_percent: bat_pct,
                            battery_charging: bat_chg,
                            on_ac_power: on_ac,
                            process_count: procs.len(),
                            thread_count,
                            uptime_secs: unsafe { GetTickCount64() } / 1000,
                        };
                        guard.processes = procs;
                        guard.cpu_history = cpu_hist.as_vec();
                        guard.ram_history = ram_hist.as_vec();
                    }
                }
            })
            .ok();

        Self {
            snapshot,
            interval_ms: interval,
            paused,
            wake,
        }
    }

    pub fn latest(&self) -> TaskSnapshot {
        self.snapshot
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn set_interval_ms(&self, interval_ms: u64) {
        self.interval_ms
            .store(interval_ms.clamp(250, 10_000), AtomicOrdering::Relaxed);
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, AtomicOrdering::Relaxed);
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(AtomicOrdering::Relaxed)
    }

    pub fn request_refresh(&self) {
        let (lock, cvar) = &*self.wake;
        if let Ok(mut g) = lock.lock() {
            g.refresh = true;
            cvar.notify_all();
        }
    }

    pub fn stop(&self) {
        let (lock, cvar) = &*self.wake;
        if let Ok(mut g) = lock.lock() {
            g.stop = true;
            cvar.notify_all();
        }
    }
}

impl Drop for TaskMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_ring_rolls_and_clamps() {
        let mut ring = HistoryRing::new(3);
        ring.push(10.0_f32);
        ring.push(150.0_f32);
        ring.push(-5.0_f32);
        ring.push(42.5_f32);
        assert_eq!(ring.len(), 3);
        assert_eq!(ring.as_vec(), vec![100.0_f32, 0.0_f32, 42.5_f32]);
        assert_eq!(ring.latest(), 42.5_f32);
    }

    #[test]
    fn cpu_delta_calculation() {
        let a = CpuTimesRaw {
            idle: 100,
            kernel: 200,
            user: 100,
        };
        let b = CpuTimesRaw {
            idle: 150,
            kernel: 300,
            user: 200,
        };
        // d_total = 200, d_idle = 50 -> 75% busy
        let pct = b.busy_percent_since(a);
        assert!((pct - 75.0_f32).abs() < 0.01_f32);
        assert_eq!(a.busy_percent_since(a), 0.0_f32);
    }

    #[test]
    fn sort_processes_orders_correctly() {
        let mut list = vec![
            ProcessInfo {
                pid: 20,
                parent_pid: 1,
                name: "zeta.exe".to_string(),
                memory_bytes: 500,
                private_bytes: 400,
                thread_count: 2,
                cpu_percent: 1.5_f32,
            },
            ProcessInfo {
                pid: 10,
                parent_pid: 1,
                name: "alpha.exe".to_string(),
                memory_bytes: 1000,
                private_bytes: 800,
                thread_count: 8,
                cpu_percent: 9.0_f32,
            },
        ];
        sort_processes(&mut list, ProcessSortBy::Memory, false);
        assert_eq!(list[0].pid, 10);
        sort_processes(&mut list, ProcessSortBy::Name, true);
        assert_eq!(list[0].name, "alpha.exe");
        sort_processes(&mut list, ProcessSortBy::Cpu, false);
        assert_eq!(list[0].pid, 10);
        sort_processes(&mut list, ProcessSortBy::Pid, false);
        assert_eq!(list[0].pid, 20);
    }

    #[test]
    fn kill_refuses_protected_pids() {
        assert!(kill_process(0).is_err());
        assert!(kill_process(4).is_err());
        assert!(kill_process(std::process::id()).is_err());
    }

    #[test]
    fn real_metrics_and_process_list_work() {
        let metrics = sample_system_metrics_once();
        assert!(metrics.ram_total_bytes > 0);
        assert!(metrics.process_count > 0);
        assert!(metrics.cpu_percent >= 0.0_f32 && metrics.cpu_percent <= 100.0_f32);
        let procs = list_processes_once();
        assert!(!procs.is_empty());
        assert!(procs.iter().any(|p| p.pid == std::process::id()));
    }
}
