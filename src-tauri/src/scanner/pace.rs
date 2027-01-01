//! 검사가 PC 전체를 느리게 만들지 않도록 드라이브에 맞춰 읽는 속도를 정한다.
//!
//! - HDD: 여러 곳을 동시에 읽으면 헤드가 오가느라 더 느려지고 다른 프로그램까지 멈춘다. 한 번에 하나씩 읽는다.
//! - SSD: CPU 코어의 절반까지만 쓴다.
//! - 검사 스레드는 우선순위를 낮춰 사용 중인 프로그램이 먼저 실행되게 한다.

use rayon::{ThreadPool, ThreadPoolBuilder};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use sysinfo::{DiskKind, Disks};

/// 종류를 알 수 없는 드라이브(USB, 네트워크 등)에서 쓰는 스레드 수.
const UNKNOWN_THREADS: usize = 2;
const MAX_THREADS: usize = 8;
/// 드라이브 목록을 다시 읽는 간격. 새로 꽂은 드라이브도 곧 알아본다.
const DISK_TTL: Duration = Duration::from_secs(60);

/// 느린 순서.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Speed {
    Hdd,
    Unknown,
    Ssd,
}

thread_local! {
    static PACED: Cell<bool> = const { Cell::new(false) };
}

/// `paths`를 읽는 작업을 그 드라이브에 맞는 스레드에서 실행한다. 여러 드라이브면 가장 느린 쪽에 맞춘다.
/// 이미 맞춰 실행 중이면 그대로 이어서 실행한다.
pub fn run<T: Send>(paths: &[PathBuf], work: impl FnOnce() -> T + Send) -> T {
    if PACED.get() {
        return work();
    }
    let disks = disks();
    let speed = paths.iter().map(|p| speed_of(p, &disks)).min().unwrap_or(Speed::Unknown);
    match pool(speed) {
        Some(pool) => pool.install(work),
        None => work(),
    }
}

fn threads(speed: Speed, cores: usize) -> usize {
    match speed {
        Speed::Hdd => 1,
        Speed::Unknown => UNKNOWN_THREADS,
        Speed::Ssd => (cores / 2).clamp(1, MAX_THREADS),
    }
}

/// 드라이브 종류마다 하나씩 두고 함께 쓴다. 같은 HDD를 검사 두 개가 동시에 읽는 일도 막는다.
fn pool(speed: Speed) -> Option<&'static ThreadPool> {
    static POOLS: [OnceLock<Option<ThreadPool>>; 3] = [const { OnceLock::new() }; 3];
    POOLS[speed as usize]
        .get_or_init(|| {
            let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
            ThreadPoolBuilder::new()
                .num_threads(threads(speed, cores))
                .start_handler(|_| {
                    PACED.set(true);
                    lower_priority();
                })
                .build()
                .ok()
        })
        .as_ref()
}

#[cfg(windows)]
fn lower_priority() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThread() -> isize;
        fn SetThreadPriority(thread: isize, priority: i32) -> i32;
    }
    const THREAD_PRIORITY_LOWEST: i32 = -2;
    // 실패해도 평소 우선순위로 검사할 뿐이다.
    unsafe {
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST);
    }
}

#[cfg(not(windows))]
fn lower_priority() {}

fn disks() -> Vec<(PathBuf, Speed)> {
    static CACHE: Mutex<Option<(Instant, Vec<(PathBuf, Speed)>)>> = Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, list)) = cache.as_ref().filter(|(at, _)| at.elapsed() < DISK_TTL) {
        return list.clone();
    }
    let list: Vec<(PathBuf, Speed)> = Disks::new_with_refreshed_list()
        .iter()
        .map(|d| {
            let speed = match d.kind() {
                DiskKind::HDD => Speed::Hdd,
                DiskKind::SSD => Speed::Ssd,
                DiskKind::Unknown(_) => Speed::Unknown,
            };
            (d.mount_point().to_path_buf(), speed)
        })
        .collect();
    *cache = Some((Instant::now(), list.clone()));
    list
}

/// 경로가 들어 있는 드라이브 중 가장 안쪽에 연결된 것을 고른다.
fn speed_of(path: &Path, disks: &[(PathBuf, Speed)]) -> Speed {
    disks
        .iter()
        .filter(|(mount, _)| crate::settings::is_within(path, mount))
        .max_by_key(|(mount, _)| mount.as_os_str().len())
        .map_or(Speed::Unknown, |(_, speed)| *speed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rayon::prelude::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn hdd_reads_one_at_a_time_and_ssd_uses_half_the_cores() {
        assert_eq!(threads(Speed::Hdd, 32), 1);
        assert_eq!([2, 8, 64].map(|c| threads(Speed::Ssd, c)), [1, 4, 8]);

        let (now, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
        pool(Speed::Hdd).unwrap().install(|| {
            (0..8).into_par_iter().for_each(|_| {
                most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(2));
                now.fetch_sub(1, Ordering::SeqCst);
            });
            // 안에서 다시 불러도 다른 스레드로 넘어가지 않는다.
            let me = std::thread::current().id();
            assert_eq!(run(&[], || std::thread::current().id()), me);
        });
        assert_eq!(most.into_inner(), 1);
    }

    #[test]
    fn picks_the_drive_that_holds_the_path() {
        let disks = [
            (PathBuf::from(r"C:\"), Speed::Ssd),
            (PathBuf::from(r"D:\"), Speed::Hdd),
            (PathBuf::from(r"C:\mnt\usb"), Speed::Unknown),
        ];
        let at = |p: &str| speed_of(Path::new(p), &disks);
        assert_eq!(at(r"C:\Users\me"), Speed::Ssd);
        assert_eq!(at(r"d:\github"), Speed::Hdd);
        assert_eq!(at(r"C:\mnt\usb\x"), Speed::Unknown);
        assert_eq!(at(r"E:\x"), Speed::Unknown);
    }
}
