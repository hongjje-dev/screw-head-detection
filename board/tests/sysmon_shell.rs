//! 보드 상태 읽기를 실제 보드에서 해 보는 시험.
//! 한 번 읽기, 감시 스레드의 새로 고침과 멈춤, 디스크 경로 바꾸기를 본다.

use screw_rs::sysmon::{self, Monitor, Params};
use std::path::Path;
use std::time::{Duration, Instant};

fn data(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name)
}

#[test]
fn read_now_on_this_machine() {
    let p = Params::default();
    let r = sysmon::read_now(&p, Path::new("/opt/screw-rs/records/no-such-day"));
    let t = sysmon::cpu_times(r.stat.as_deref());
    assert!(t.iter().any(|(k, _)| k == "cpu") && t.len() >= 2, "{t:?}");
    let (used, total) = sysmon::memory(r.meminfo.as_deref());
    assert!(used.is_some_and(|u| u > 0) && total.is_some_and(|t| t > 1000));
    let (free, size) = r.disk.expect("없는 폴더는 있는 위 폴더로 본다");
    assert!(size >= free && size > 0);
}

#[test]
fn monitor_thread_updates_and_stops_quickly() {
    let p = Params {
        stat: data("misc_sysmon_stat1.txt"),
        meminfo: data("misc_sysmon_meminfo.txt"),
        temp: data("misc_sysmon_temp0.txt"),
        npu_load: data("misc_sysmon_npu.txt"),
        interval: Duration::from_millis(20),
        ..Params::default()
    };
    let m = Monitor::start_with(Path::new("/"), p);
    std::thread::sleep(Duration::from_millis(80));
    let (sys, up) = m.read();
    assert_eq!(sys.cpu, None, "같은 /proc/stat 글만 보니 사용률을 셀 수 없다");
    assert!(sys.mem_total.is_some() && sys.temp.is_some() && sys.disk_total.is_some());
    assert_eq!(sys.npu, None, "늘 같은 NPU 값");
    assert_eq!(sys.cores.len(), 4);
    assert!(up < 5);
    let t0 = Instant::now();
    drop(m);
    assert!(t0.elapsed() < Duration::from_millis(500), "놓으면 곧 멈춘다");
}

#[test]
fn monitor_follows_a_new_disk_path() {
    let shm = Path::new("/dev/shm");
    let (Some(root), Some(tmp)) = (sysmon::statvfs_bytes(Path::new("/")), sysmon::statvfs_bytes(shm)) else {
        eprintln!("건너뜀: /dev/shm 이 없다");
        return;
    };
    if root.1 == tmp.1 {
        eprintln!("건너뜀: / 와 /dev/shm 의 크기가 같다");
        return;
    }
    let p = Params { interval: Duration::from_millis(20), ..Params::default() };
    let m = Monitor::start_with(Path::new("/"), p);
    std::thread::sleep(Duration::from_millis(60));
    let before = m.read().0.disk_total;
    m.set_disk(shm);
    assert_eq!(m.disk_path(), shm);
    std::thread::sleep(Duration::from_millis(120));
    let after = m.read().0.disk_total;
    assert!(before.is_some() && after.is_some() && before != after, "{before:?} → {after:?}");
    m.set_disk(Path::new("/"));
    std::thread::sleep(Duration::from_millis(120));
    assert_eq!(m.read().0.disk_total, before, "되돌리면 다시 / 의 숫자");
}
