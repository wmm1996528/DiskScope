use libproc::{
    pid_rusage::{RUsageInfoV0, pidrusage},
    proc_pid::{name, pidinfo, pidpath},
    processes::{ProcFilter, pids_by_type},
    task_info::TaskAllInfo,
};
use nix::{
    sys::signal::{Signal, kill},
    unistd::{Pid, geteuid, getuid},
};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, path::Path, process::Command};
use tauri::AppHandle;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

#[derive(Serialize)]
struct SystemMemory {
    total: u64,
    anonymous: u64,
    wired: u64,
    compressed: u64,
    swap: Option<u64>,
    pressure: Option<u8>,
}

fn swap_bytes(line: &str) -> Option<u64> {
    let value = line
        .split_once("used")?
        .1
        .split_once('=')?
        .1
        .split_whitespace()
        .next()?;
    let factor = match value.chars().last()? {
        'K' => 1024.,
        'M' => 1048576.,
        'G' => 1073741824.,
        _ => return None,
    };
    let amount: f64 = value.get(..value.len() - 1)?.parse().ok()?;
    Some((amount * factor).round() as u64)
}

fn parse_system(vm: &str, stats: &str) -> Option<SystemMemory> {
    let page_size = vm
        .lines()
        .next()?
        .split_once("page size of ")?
        .1
        .split_whitespace()
        .next()?
        .parse::<u64>()
        .ok()
        .filter(|v| *v > 0)?;
    let bytes = |field: &str| {
        vm.lines()
            .find_map(|line| line.strip_prefix(field))?
            .trim()
            .trim_end_matches('.')
            .parse::<u64>()
            .ok()?
            .checked_mul(page_size)
    };
    let mut lines = stats.lines();
    let total = lines.next()?.trim().parse().ok().filter(|v| *v > 0)?;
    Some(SystemMemory {
        total,
        anonymous: bytes("Anonymous pages:")?,
        wired: bytes("Pages wired down:")?,
        // "stored" is the uncompressed page count, not the RAM occupied.
        compressed: bytes("Pages occupied by compressor:")?,
        swap: lines.next().and_then(swap_bytes),
        pressure: lines.next().and_then(|v| v.trim().parse().ok()),
    })
}

fn system_memory() -> Result<SystemMemory, String> {
    let vm = Command::new("/usr/bin/vm_stat")
        .env("LC_ALL", "C")
        .output()
        .map_err(|e| format!("无法读取内存页统计 · {e}"))?;
    let stats = Command::new("/usr/sbin/sysctl")
        .env("LC_ALL", "C")
        .args([
            "-n",
            "hw.memsize",
            "vm.swapusage",
            "kern.memorystatus_vm_pressure_level",
        ])
        .output()
        .map_err(|e| format!("无法读取系统内存 · {e}"))?;
    parse_system(
        &String::from_utf8_lossy(&vm.stdout),
        &String::from_utf8_lossy(&stats.stdout),
    )
    .ok_or_else(|| "无法解析 macOS 内存统计，请重试".into())
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
pub struct Identity {
    pid: i32,
    uid: u32,
    started: String,
    path: String,
}

#[derive(Serialize)]
struct Process {
    key: Identity,
    name: String,
    bytes: u64,
    rss_only: bool,
    threads: Option<i32>,
    mine: bool,
    protected: Option<&'static str>,
}

fn protection(key: &Identity, real_uid: u32) -> Option<&'static str> {
    if key.pid <= 1 || u32::try_from(key.pid).ok() == Some(std::process::id()) {
        return Some("系统核心进程或 DiskScope 自身");
    }
    if key.uid == 0 || key.uid != real_uid || key.uid != getuid().as_raw() || getuid() != geteuid()
    {
        return Some("仅允许结束当前用户的普通进程");
    }
    let path = Path::new(&key.path);
    let Some(executable) = path.file_name().and_then(|s| s.to_str()) else {
        return Some("无法核实进程身份");
    };
    if !path.is_absolute() || key.started.is_empty() || key.started == "0.0" {
        return Some("无法核实进程身份");
    }
    if [
        "/System/Library",
        "/System/Volumes/Preboot/Cryptexes",
        "/usr/libexec",
        "/usr/sbin",
        "/sbin",
    ]
    .iter()
    .any(|root| path.starts_with(root))
        || executable.starts_with("com.apple.WebKit.")
        || matches!(
            executable,
            "loginwindow"
                | "WindowServer"
                | "launchd"
                | "Dock"
                | "Finder"
                | "SystemUIServer"
                | "kernel_task"
        )
    {
        return Some("受保护的系统服务");
    }
    None
}

fn read_process(pid: i32) -> Option<Process> {
    let info = pidinfo::<TaskAllInfo>(pid, 0).ok()?;
    let bsd = info.pbsd;
    if bsd.pbi_pid != u32::try_from(pid).ok()? || bsd.pbi_status == 5 {
        return None;
    }
    let key = Identity {
        pid,
        uid: bsd.pbi_uid,
        started: format!("{}.{}", bsd.pbi_start_tvsec, bsd.pbi_start_tvusec),
        path: pidpath(pid).unwrap_or_default(),
    };
    let label = Path::new(&key.path)
        .file_name()
        .and_then(|s| s.to_str())
        .map(str::to_owned)
        .or_else(|| name(pid).ok())
        .unwrap_or_else(|| format!("PID {pid}"));
    let footprint = pidrusage::<RUsageInfoV0>(pid)
        .ok()
        .map(|r| r.ri_phys_footprint)
        .filter(|n| *n > 0);
    Some(Process {
        protected: protection(&key, bsd.pbi_ruid),
        mine: key.uid == getuid().as_raw(),
        key,
        name: label,
        bytes: footprint.unwrap_or(info.ptinfo.pti_resident_size),
        rss_only: footprint.is_none(),
        threads: Some(info.ptinfo.pti_threadnum),
    })
}

#[derive(Serialize)]
pub struct Snapshot {
    system: SystemMemory,
    rows: Vec<Process>,
    skipped: usize,
}

// macOS restricts task inspection across accounts. ps only supplies read-only
// values here. Never derive a signal target or read command arguments from ps.
fn read_only_row(line: &str) -> Option<Process> {
    let mut fields = line.split_whitespace();
    let pid = fields.next()?.parse().ok()?;
    let uid = fields.next()?.parse().ok()?;
    let bytes = fields.next()?.parse::<u64>().ok()?.checked_mul(1024)?;
    let label = fields.collect::<Vec<_>>().join(" ");
    if label.is_empty() || bytes == 0 {
        return None;
    }
    Some(Process {
        key: Identity {
            pid,
            uid,
            started: String::new(),
            path: String::new(),
        },
        name: label,
        mine: uid == getuid().as_raw(),
        bytes,
        rss_only: true,
        threads: None,
        protected: Some("无法验证进程身份或权限不足，仅显示常驻内存"),
    })
}

fn snapshot() -> Result<Snapshot, String> {
    let system = system_memory()?;
    let pids = pids_by_type(ProcFilter::All).map_err(|e| format!("无法读取进程列表 · {e}"))?;
    let mut rows = Vec::with_capacity(pids.len());
    let mut skipped = HashSet::new();
    for pid in pids
        .into_iter()
        .filter_map(|p| i32::try_from(p).ok())
        .filter(|p| *p > 0)
    {
        if let Some(row) = read_process(pid) {
            rows.push(row);
        } else {
            skipped.insert(pid);
        }
    }
    if !skipped.is_empty()
        && let Ok(ps) = Command::new("/bin/ps")
            .args(["-Ac", "-o", "pid=,uid=,rss=,comm="])
            .output()
        && ps.status.success()
    {
        rows.extend(
            String::from_utf8_lossy(&ps.stdout)
                .lines()
                .filter_map(read_only_row)
                .filter(|p| skipped.remove(&p.key.pid)),
        );
    }
    Ok(Snapshot {
        system,
        rows,
        skipped: skipped.len(),
    })
}

#[tauri::command]
pub async fn memory_snapshot() -> Result<Snapshot, String> {
    tauri::async_runtime::spawn_blocking(snapshot)
        .await
        .map_err(|e| e.to_string())?
}

fn checked_target(key: &Identity) -> Result<Process, String> {
    if key.pid <= 1 {
        return Err("进程编号无效或受保护".into());
    }
    let current = read_process(key.pid).ok_or("进程已退出或无法读取")?;
    if current.key != *key {
        return Err("进程身份已变化，操作已取消".into());
    }
    if let Some(reason) = current.protected {
        return Err(reason.into());
    }
    Ok(current)
}

fn send_kill(key: &Identity) -> Result<(), String> {
    // Re-read native metadata after the confirmation sheet, even for a paused snapshot.
    let target = checked_target(key)?;
    kill(Pid::from_raw(target.key.pid), Signal::SIGKILL)
        .map_err(|e| format!("无法强制结束进程 · {e}"))
}

#[tauri::command]
pub async fn force_quit(
    app: AppHandle,
    window: tauri::WebviewWindow,
    key: Identity,
) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let row = checked_target(&key)?;
        let approved = app
            .dialog()
            .message(format!(
                "强制结束“{}”（PID {}）？\n\n{}\n\n进程会立即终止，未保存的更改将丢失。",
                row.name, row.key.pid, row.key.path
            ))
            .parent(&window)
            .title("DiskScope")
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::OkCancelCustom(
                "强制结束".into(),
                "取消".into(),
            ))
            .blocking_show();
        if approved {
            send_kill(&key)?;
        }
        Ok(approved)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;

    #[test]
    fn parses_native_pages_and_swap() {
        for page in [4096, 16384] {
            let vm = format!(
                "Mach Virtual Memory Statistics: (page size of {page} bytes)\nPages wired down: 3.\nAnonymous pages: 4.\nPages stored in compressor: 20.\nPages occupied by compressor: 5."
            );
            let result = parse_system(
                &vm,
                "25769803776\ntotal = 10.00M used = 1.50M free = 8.50M (encrypted)\n2",
            )
            .unwrap();
            assert_eq!(result.wired, 3 * page);
            assert_eq!(result.anonymous, 4 * page);
            assert_eq!(result.compressed, 5 * page);
            assert_eq!(result.swap, Some(1572864));
            assert_eq!(result.pressure, Some(2));
            assert_eq!(parse_system(&vm, "1024").unwrap().pressure, None);
        }
        assert!(parse_system("", "").is_none());
    }

    #[test]
    fn fallback_is_read_only() {
        let row = read_only_row("    10  0  1024  Process Name").unwrap();
        assert_eq!(row.bytes, 1024 * 1024);
        assert_eq!(row.name, "Process Name");
        assert!(row.rss_only && row.protected.is_some() && row.key.path.is_empty());
        assert!(read_only_row("invalid").is_none());
    }

    #[test]
    fn snapshot_protects_self() {
        let start = std::time::Instant::now();
        let result = snapshot().unwrap();
        eprintln!(
            "{} rows, {} skipped, {} other users, elapsed {:?}",
            result.rows.len(),
            result.skipped,
            result.rows.iter().filter(|r| !r.mine).count(),
            start.elapsed()
        );
        assert!(result.system.total > 0);
        let own = result
            .rows
            .iter()
            .find(|p| p.key.pid == Pid::this().as_raw())
            .unwrap();
        assert!(own.bytes > 0 && own.protected.is_some());
        assert!(checked_target(&own.key).is_err());
    }

    #[test]
    fn rejects_groups_system_and_other_users() {
        let uid = getuid().as_raw();
        let mut key = Identity {
            pid: 0,
            uid,
            started: "123.1".into(),
            path: "/bin/sleep".into(),
        };
        for pid in [-99, -1, 0, 1] {
            key.pid = pid;
            assert!(checked_target(&key).is_err());
        }
        key.pid = 1234;
        assert!(protection(&key, uid.wrapping_add(1)).is_some());
        key.path = "/System/Library/CoreServices/Finder.app/Contents/MacOS/Finder".into();
        assert!(protection(&key, uid).is_some());
        key.path = "/Library/Apple/System/Library/com.apple.WebKit.WebContent".into();
        assert!(protection(&key, uid).is_some());
        key.path.clear();
        assert!(protection(&key, uid).is_some());
    }

    #[test]
    fn only_signals_matching_disposable_child() {
        if getuid().is_root() {
            return;
        }
        let mut child = Command::new("/bin/sleep").arg("15").spawn().unwrap();
        let mut key = read_process(i32::try_from(child.id()).unwrap())
            .unwrap()
            .key;
        let started = std::mem::take(&mut key.started);
        assert!(send_kill(&key).is_err());
        assert!(child.try_wait().unwrap().is_none());
        key.started = started;
        send_kill(&key).unwrap();
        assert_eq!(child.wait().unwrap().signal(), Some(Signal::SIGKILL as i32));
        assert!(checked_target(&key).is_err());
    }
}
