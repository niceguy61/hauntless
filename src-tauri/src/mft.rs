//! NTFS 드라이브 전체의 파일 목록(MFT)을 통째로 읽어 폴더를 하나씩 여는 것보다 빠르게 크기를 구한다.
//!
//! 드라이브를 직접 읽으려면 관리자 권한이 필요하다. 앱 전체를 관리자로 띄우지 않고, 같은 실행 파일을
//! `--read-mft`로 한 번 더 띄워 목록만 읽어 넘기게 한다. 도우미는 드라이브를 읽기만 하고 파일을 만들지 않는다.

use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const HELPER_FLAG: &str = "--read-mft";
/// 최상위 폴더의 번호. 이보다 조금 뒤까지는 파일 시스템이 쓰는 파일이다.
pub const ROOT: u32 = 5;
const FIRST_USER: u32 = 24;
const CHUNK: u64 = 1024 * 1024;
const SECTOR: usize = 512;
const CONNECT_WAIT: Duration = Duration::from_secs(30);
const TOKEN: usize = 32;

const ATTR_LIST: u32 = 0x20;
const FILE_NAME: u32 = 0x30;
const DATA: u32 = 0x80;
const END: u32 = 0xffff_ffff;

/// MFT 항목 하나에서 읽은 것. 속성이 많은 파일은 여러 항목으로 나뉘므로 `id`가 같은 것을 합쳐야 한다.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Entry {
    pub id: u32,
    /// 나뉜 항목이 아니라 파일의 기본 항목인지.
    pub base: bool,
    pub dir: bool,
    /// 상위 폴더 번호와 이름. 하드 링크는 첫 이름만 쓴다.
    pub name: Option<(u32, String)>,
    pub size: Option<u64>,
}

// ── NTFS 읽기 ─────────────────────────────────────────────────────────────
// 손상된 드라이브에서도 멈추지 않도록 모든 위치를 확인하며 읽는다.

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at.checked_add(2)?)?.try_into().ok()?))
}
fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}
fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at.checked_add(8)?)?.try_into().ok()?))
}
/// 파일 참조에서 번호만 남긴다. 위 16비트는 재사용 횟수다.
fn record_no(reference: u64) -> Option<u32> {
    u32::try_from(reference & 0xffff_ffff_ffff).ok()
}

/// 연속된 클러스터. `lcn`이 None이면 비어 있는 구간이다.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Run {
    vcn: u64,
    lcn: Option<u64>,
    len: u64,
}

fn runs(mut b: &[u8], mut vcn: u64) -> Option<Vec<Run>> {
    let mut out = Vec::new();
    let mut lcn: i64 = 0;
    loop {
        let head = *b.first()?;
        if head == 0 {
            return Some(out);
        }
        let (n, m) = ((head & 15) as usize, (head >> 4) as usize);
        if n == 0 || n > 8 || m > 8 {
            return None;
        }
        let mut len = [0u8; 8];
        len[..n].copy_from_slice(b.get(1..1 + n)?);
        let len = u64::from_le_bytes(len);
        let at = if m == 0 {
            None
        } else {
            let raw = b.get(1 + n..1 + n + m)?;
            let mut off = [if raw[m - 1] & 0x80 != 0 { 0xff } else { 0 }; 8];
            off[..m].copy_from_slice(raw);
            lcn = lcn.checked_add(i64::from_le_bytes(off))?;
            Some(u64::try_from(lcn).ok()?)
        };
        out.push(Run { vcn, lcn: at, len });
        vcn = vcn.checked_add(len)?;
        b = b.get(1 + n + m..)?;
    }
}

/// 항목의 속성을 차례로 훑는다. (종류, 이름 길이, 속성 전체)
fn attributes(rec: &[u8]) -> impl Iterator<Item = (u32, u8, &[u8])> {
    let mut at = u16_at(rec, 20).unwrap_or(0) as usize;
    std::iter::from_fn(move || {
        let kind = u32_at(rec, at).filter(|k| *k != END && at >= 24)?;
        let len = u32_at(rec, at + 4)? as usize;
        let body = rec.get(at..at.checked_add(len)?).filter(|b| b.len() >= 24)?;
        at += len;
        Some((kind, body[9], body))
    })
}

fn resident(attr: &[u8]) -> Option<&[u8]> {
    let (len, at) = (u32_at(attr, 16)? as usize, u16_at(attr, 20)? as usize);
    (attr[8] == 0).then(|| attr.get(at..at.checked_add(len)?)).flatten()
}

/// 섹터 끝마다 바꿔 둔 두 바이트를 되돌린다. 쓰다 만 항목이면 false.
fn fix_up(rec: &mut [u8]) -> bool {
    let (Some(at), Some(count)) = (u16_at(rec, 4), u16_at(rec, 6)) else { return false };
    let (at, count) = (at as usize, count as usize);
    if !rec.starts_with(b"FILE") || count != rec.len() / SECTOR + 1 {
        return false;
    }
    let Some(list) = rec.get(at..at + count * 2).map(<[u8]>::to_vec) else { return false };
    for i in 1..count {
        let end = i * SECTOR;
        if rec[end - 2..end] != list[..2] {
            return false;
        }
        rec[end - 2..end].copy_from_slice(&list[i * 2..i * 2 + 2]);
    }
    true
}

fn parse(no: u32, rec: &mut [u8]) -> Option<Entry> {
    if !fix_up(rec) {
        return None;
    }
    let flags = u16_at(rec, 22)?;
    if flags & 1 == 0 {
        return None;
    }
    let owner = record_no(u64_at(rec, 32)?)?;
    let mut e = Entry {
        id: if owner == 0 { no } else { owner },
        base: owner == 0,
        dir: flags & 2 != 0,
        ..Default::default()
    };
    for (kind, name_len, attr) in attributes(rec) {
        match kind {
            FILE_NAME if e.name.is_none() => e.name = resident(attr).and_then(file_name),
            // 이름이 있는 데이터는 파일 크기에 들어가지 않는 덧붙인 정보다.
            DATA if name_len == 0 => {
                let size = match resident(attr) {
                    Some(v) => Some(v.len() as u64),
                    // 여러 조각이면 첫 조각에만 전체 크기가 있다.
                    None if u64_at(attr, 16) == Some(0) => u64_at(attr, 48),
                    None => None,
                };
                e.size = e.size.or(size);
            }
            _ => {}
        }
    }
    Some(e)
}

fn file_name(v: &[u8]) -> Option<(u32, String)> {
    const DOS_ONLY: u8 = 2;
    if *v.get(65)? == DOS_ONLY {
        return None;
    }
    let raw = v.get(66..66 + *v.get(64)? as usize * 2)?;
    let wide: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    Some((record_no(u64_at(v, 0)?)?, String::from_utf16_lossy(&wide)))
}

struct Volume<R> {
    disk: R,
    cluster: u64,
    record: usize,
    /// MFT가 놓인 곳과 길이.
    runs: Vec<Run>,
    len: u64,
}

fn bad(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_string())
}

impl<R: Read + Seek> Volume<R> {
    fn open(mut disk: R) -> io::Result<Self> {
        let mut boot = vec![0u8; 4096];
        disk.seek(SeekFrom::Start(0))?;
        disk.read_exact(&mut boot)?;
        if &boot[3..11] != b"NTFS    " {
            return Err(bad("not NTFS"));
        }
        let sector = u16_at(&boot, 11).unwrap_or(0) as u64;
        // 128보다 크면 2의 거듭제곱으로 적은 값이다.
        let per = match boot[13] {
            n @ 0..=128 => n as u64,
            n => 1u64.checked_shl(256 - n as u32).unwrap_or(0),
        };
        let cluster = sector * per;
        let record = match boot[64] as i8 {
            n if n > 0 => n as u64 * cluster,
            n => 1u64.checked_shl(n.unsigned_abs() as u32).unwrap_or(0),
        };
        if !cluster.is_power_of_two() || cluster < 512 || cluster > 2 * CHUNK {
            return Err(bad("cluster size"));
        }
        if !record.is_power_of_two() || !(1024..=65536).contains(&record) {
            return Err(bad("record size"));
        }
        let start = u64_at(&boot, 48).unwrap_or(0);
        let first = Run { vcn: 0, lcn: Some(start), len: record.div_ceil(cluster) };
        let mut v = Self { disk, cluster, record: record as usize, runs: vec![first], len: record };
        v.find_mft()?;
        Ok(v)
    }

    /// 0번 항목이 MFT 자신을 가리킨다. 조각이 많으면 나머지 위치가 다른 항목에 나뉘어 있다.
    fn find_mft(&mut self) -> io::Result<()> {
        let rec = self.record_at(0)?;
        let mut list: Option<Vec<u8>> = None;
        let mut found = Vec::new();
        for (kind, name_len, attr) in attributes(&rec) {
            if kind == ATTR_LIST {
                list = Some(match resident(attr) {
                    Some(v) => v.to_vec(),
                    None => {
                        let (at, size) = (u16_at(attr, 32), u64_at(attr, 48));
                        let runs = at.and_then(|a| runs(attr.get(a as usize..)?, 0));
                        let (Some(r), Some(size)) = (runs, size.filter(|s| *s <= CHUNK)) else {
                            return Err(bad("attribute list"));
                        };
                        self.read_runs(&r, 0, size as usize)?
                    }
                });
            } else if kind == DATA && name_len == 0 && attr[8] == 1 {
                found.extend(data_runs(attr).ok_or_else(|| bad("MFT location"))?);
                self.len = u64_at(attr, 48).unwrap_or(0);
            }
        }
        if found.is_empty() {
            return Err(bad("MFT location"));
        }
        self.runs = found;
        // 뒤쪽 위치를 적은 항목은 이미 아는 위치 안에 있으므로 순서대로 이어 붙인다.
        let mut more = Vec::new();
        let mut rest = list.as_deref().unwrap_or_default();
        while let (Some(kind), Some(len)) = (u32_at(rest, 0), u16_at(rest, 4)) {
            if kind == DATA && rest.get(6) == Some(&0) {
                let no = u64_at(rest, 16).and_then(record_no).ok_or_else(|| bad("attribute list"))?;
                let vcn = u64_at(rest, 8).unwrap_or(0);
                if vcn > 0 && !more.contains(&(vcn, no)) {
                    more.push((vcn, no));
                }
            }
            rest = match rest.get(len as usize..) {
                Some(r) if len > 0 => r,
                _ => break,
            };
        }
        more.sort();
        for (vcn, no) in more {
            let rec = self.record_at(no as u64)?;
            for (kind, name_len, attr) in attributes(&rec) {
                if kind == DATA && name_len == 0 && attr[8] == 1 && u64_at(attr, 16) == Some(vcn) {
                    self.runs.extend(data_runs(attr).ok_or_else(|| bad("MFT location"))?);
                }
            }
        }
        let known = self.runs.iter().map(|r| r.len).sum::<u64>().saturating_mul(self.cluster);
        // 일부만 읽은 결과를 전체인 것처럼 보여 주지 않는다.
        if self.len == 0 || known < self.len || self.len / self.record as u64 > u32::MAX as u64 {
            return Err(bad("MFT length"));
        }
        Ok(())
    }

    fn record_at(&mut self, no: u64) -> io::Result<Vec<u8>> {
        let runs = self.runs.clone();
        let mut rec = self.read_runs(&runs, no * self.record as u64, self.record)?;
        if fix_up(&mut rec) { Ok(rec) } else { Err(bad("MFT record")) }
    }

    /// 드라이브는 섹터 단위로만 읽을 수 있으므로 클러스터에 맞춰 읽고 필요한 부분만 남긴다.
    fn read_runs(&mut self, runs: &[Run], at: u64, len: usize) -> io::Result<Vec<u8>> {
        let c = self.cluster;
        let (first, last) = (at / c, (at + len as u64).div_ceil(c));
        let mut out = vec![0u8; ((last - first) * c) as usize];
        let mut vcn = first;
        while vcn < last {
            let run = runs
                .iter()
                .find(|r| r.vcn <= vcn && vcn - r.vcn < r.len)
                .ok_or_else(|| bad("outside file"))?;
            let n = (run.len - (vcn - run.vcn)).min(last - vcn);
            if let Some(lcn) = run.lcn {
                let pos = (lcn + (vcn - run.vcn)).checked_mul(c).ok_or_else(|| bad("outside drive"))?;
                let to = ((vcn - first) * c) as usize;
                self.disk.seek(SeekFrom::Start(pos))?;
                self.disk.read_exact(&mut out[to..to + (n * c) as usize])?;
            }
            vcn += n;
        }
        let skip = (at - first * c) as usize;
        out.drain(..skip);
        out.truncate(len);
        Ok(out)
    }

    fn records(&self) -> u64 {
        self.len / self.record as u64
    }

    fn entries(&mut self, mut each: impl FnMut(Entry) -> io::Result<()>) -> io::Result<()> {
        let runs = self.runs.clone();
        let end = self.records() * self.record as u64;
        let step = CHUNK.max(self.cluster);
        let mut at = 0;
        while at < end {
            let mut buf = self.read_runs(&runs, at, step.min(end - at) as usize)?;
            let first = at / self.record as u64;
            for (i, rec) in buf.chunks_exact_mut(self.record).enumerate() {
                if let Some(e) = parse(first as u32 + i as u32, rec) {
                    each(e)?;
                }
            }
            at += step;
        }
        Ok(())
    }
}

fn data_runs(attr: &[u8]) -> Option<Vec<Run>> {
    runs(attr.get(u16_at(attr, 32)? as usize..)?, u64_at(attr, 16)?)
}

// ── 도우미와 주고받기 ─────────────────────────────────────────────────────

const HAS_NAME: u8 = 1;
const HAS_SIZE: u8 = 2;
const IS_DIR: u8 = 4;
const IS_BASE: u8 = 8;
const DONE: u8 = 0xff;
const FAILED: u8 = 0xfe;

fn send(out: &mut impl Write, e: &Entry) -> io::Result<()> {
    let flag = |on: bool, f: u8| if on { f } else { 0 };
    out.write_all(&[flag(e.name.is_some(), HAS_NAME)
        | flag(e.size.is_some(), HAS_SIZE)
        | flag(e.dir, IS_DIR)
        | flag(e.base, IS_BASE)])?;
    out.write_all(&e.id.to_le_bytes())?;
    if let Some(size) = e.size {
        out.write_all(&size.to_le_bytes())?;
    }
    if let Some((parent, name)) = &e.name {
        out.write_all(&parent.to_le_bytes())?;
        out.write_all(&(name.len() as u16).to_le_bytes())?;
        out.write_all(name.as_bytes())?;
    }
    Ok(())
}

/// 다음 항목. 드라이브 하나가 끝나면 None.
fn receive(from: &mut impl Read) -> io::Result<Option<Entry>> {
    let flags = u8::from_le_bytes(take(from)?);
    match flags {
        DONE => return Ok(None),
        FAILED => return Err(bad("helper failed")),
        _ => {}
    }
    let id = u32::from_le_bytes(take(from)?);
    let size = (flags & HAS_SIZE != 0).then(|| take(from).map(u64::from_le_bytes)).transpose()?;
    let name = if flags & HAS_NAME != 0 {
        let parent = u32::from_le_bytes(take(from)?);
        let mut raw = vec![0u8; u16::from_le_bytes(take(from)?) as usize];
        from.read_exact(&mut raw)?;
        Some((parent, String::from_utf8_lossy(&raw).into_owned()))
    } else {
        None
    };
    Ok(Some(Entry { id, base: flags & IS_BASE != 0, dir: flags & IS_DIR != 0, name, size }))
}

fn take<const N: usize>(from: &mut impl Read) -> io::Result<[u8; N]> {
    let mut b = [0u8; N];
    from.read_exact(&mut b)?;
    Ok(b)
}

/// 관리자 권한으로 실행된 도우미의 일. `args`는 `드라이브 글자들, 포트, 확인용 글자`.
pub fn helper(args: &[String]) -> Option<()> {
    let [drives, port, token] = args else { return None };
    let port: u16 = port.parse().ok()?;
    if token.len() != TOKEN || !drives.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let mut out = BufWriter::with_capacity(256 * 1024, TcpStream::connect(("127.0.0.1", port)).ok()?);
    out.write_all(token.as_bytes()).ok()?;
    for d in drives.chars() {
        // 앱이 검사를 멈추면 연결이 끊겨 여기서 끝난다.
        stream(std::fs::File::open(format!(r"\\.\{d}:")), &mut out).ok()?;
    }
    out.flush().ok()
}

fn stream<R: Read + Seek>(disk: io::Result<R>, out: &mut impl Write) -> io::Result<()> {
    let volume = disk.and_then(Volume::open);
    let mut volume = match volume {
        Ok(v) => v,
        Err(_) => {
            out.write_all(&0u64.to_le_bytes())?;
            return out.write_all(&[FAILED]);
        }
    };
    out.write_all(&volume.records().to_le_bytes())?;
    let end = match volume.entries(|e| send(out, &e)) {
        Ok(()) => DONE,
        Err(_) => FAILED,
    };
    out.write_all(&[end])
}

/// 드라이브의 파일과 폴더. 번호가 곧 위치다.
#[derive(Default)]
pub struct Table {
    pub items: Vec<Item>,
}

#[derive(Default, Clone)]
pub struct Item {
    pub parent: u32,
    pub size: u64,
    pub name: Box<str>,
    pub dir: bool,
    used: bool,
}

impl Table {
    fn add(&mut self, e: Entry) {
        let i = e.id as usize;
        if self.items.len() <= i {
            self.items.resize(i + 1, Item::default());
        }
        let item = &mut self.items[i];
        if e.base {
            (item.used, item.dir) = (true, e.dir);
        }
        if let Some(size) = e.size {
            item.size = size;
        }
        if let Some((parent, name)) = e.name.filter(|_| item.name.is_empty()) {
            (item.parent, item.name) = (parent, name.into());
        }
    }

    /// 폴더 번호별 하위 항목. 지워진 항목과 파일 시스템이 쓰는 파일은 뺀다.
    pub fn children(&self) -> Vec<Vec<u32>> {
        let mut out = vec![Vec::new(); self.items.len()];
        for (i, item) in self.items.iter().enumerate().skip(FIRST_USER as usize) {
            let parent = item.parent as usize;
            if item.used && !item.name.is_empty() && self.items.get(parent).is_some_and(|p| p.dir) {
                out[parent].push(i as u32);
            }
        }
        out
    }
}

fn read_table(from: &mut impl Read, mut note: impl FnMut(u64)) -> io::Result<Table> {
    let total = u64::from_le_bytes(take(from)?);
    let mut table = Table::default();
    let mut n = 0;
    while let Some(e) = receive(from)? {
        if e.id as u64 >= total {
            continue;
        }
        n += 1;
        if n % 20_000 == 0 {
            note(n);
        }
        table.add(e);
    }
    Ok(table)
}

/// `X:\` 꼴이면 드라이브 글자.
pub fn drive_letter(path: &str) -> Option<char> {
    let mut c = path.chars();
    let letter = c.next().filter(char::is_ascii_alphabetic)?;
    matches!(c.as_str(), ":" | r":\" | ":/").then_some(letter.to_ascii_uppercase())
}

/// 도우미를 띄워 드라이브마다 목록을 받는다. 중간에 멈추면 None.
pub fn read_drives(
    drives: &[char],
    cancel: &AtomicBool,
    note: impl Fn(u64),
) -> Result<Option<Vec<Table>>, String> {
    let failed = |e: io::Error| {
        msg!(
            "드라이브를 빠르게 읽지 못했습니다. 용량 검사를 대신 써 주세요. ({e})",
            "Could not read the drive quickly. Use the regular scan instead. ({e})"
        )
    };
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(failed)?;
    let port = listener.local_addr().map_err(failed)?.port();
    let token = uuid::Uuid::new_v4().simple().to_string();
    let exe = std::env::current_exe().map_err(failed)?;
    let letters: String = drives.iter().collect();
    crate::shell::open("runas", &exe, &format!("{HELPER_FLAG} {letters} {port} {token}"))?;

    let Some(stream) = accept(&listener, &token, cancel).map_err(failed)? else { return Ok(None) };
    receive_all(stream, drives.len(), cancel, note).map_err(failed)
}

fn accept(listener: &TcpListener, token: &str, cancel: &AtomicBool) -> io::Result<Option<TcpStream>> {
    listener.set_nonblocking(true)?;
    let start = Instant::now();
    while start.elapsed() < CONNECT_WAIT {
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        match listener.accept() {
            Ok((mut s, _)) => {
                s.set_nonblocking(false)?;
                s.set_read_timeout(Some(Duration::from_secs(5)))?;
                // 다른 프로그램이 보낸 연결은 받지 않는다.
                if take::<TOKEN>(&mut s).is_ok_and(|t| t == token.as_bytes()) {
                    return Ok(Some(s));
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(e),
        }
    }
    Err(io::ErrorKind::TimedOut.into())
}

fn receive_all(
    stream: TcpStream,
    count: usize,
    cancel: &AtomicBool,
    note: impl Fn(u64),
) -> io::Result<Option<Vec<Table>>> {
    stream.set_read_timeout(Some(Duration::from_secs(60)))?;
    let closer = stream.try_clone()?;
    let done = AtomicBool::new(false);
    let result = std::thread::scope(|s| {
        s.spawn(|| {
            while !done.load(Ordering::Relaxed) {
                if cancel.load(Ordering::Relaxed) {
                    let _ = closer.shutdown(std::net::Shutdown::Both);
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        let mut from = BufReader::with_capacity(256 * 1024, stream);
        let base = std::cell::Cell::new(0);
        let tables = (0..count)
            .map(|_| {
                let t = read_table(&mut from, |n| note(base.get() + n))?;
                base.set(base.get() + t.items.len() as u64);
                Ok(t)
            })
            .collect::<io::Result<Vec<Table>>>();
        done.store(true, Ordering::Relaxed);
        tables
    });
    if cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }
    result.map(Some)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::Cursor;

    const REC: usize = 1024;
    const CLUSTER: usize = 4096;

    fn attr(kind: u32, value: &[u8]) -> Vec<u8> {
        let len = (24 + value.len()).next_multiple_of(8);
        let mut a = vec![0u8; len];
        a[..4].copy_from_slice(&kind.to_le_bytes());
        a[4..8].copy_from_slice(&(len as u32).to_le_bytes());
        a[16..20].copy_from_slice(&(value.len() as u32).to_le_bytes());
        a[20] = 24;
        a[24..24 + value.len()].copy_from_slice(value);
        a
    }
    fn spread(kind: u32, vcn: u64, size: u64, runs: &[u8]) -> Vec<u8> {
        let len = (64 + runs.len()).next_multiple_of(8);
        let mut a = vec![0u8; len];
        a[..4].copy_from_slice(&kind.to_le_bytes());
        a[4..8].copy_from_slice(&(len as u32).to_le_bytes());
        a[8] = 1;
        a[16..24].copy_from_slice(&vcn.to_le_bytes());
        a[32] = 64;
        a[48..56].copy_from_slice(&size.to_le_bytes());
        a[64..64 + runs.len()].copy_from_slice(runs);
        a
    }
    fn name(parent: u64, space: u8, text: &str) -> Vec<u8> {
        let wide: Vec<u16> = text.encode_utf16().collect();
        let mut v = vec![0u8; 66];
        v[..8].copy_from_slice(&(parent | 3 << 48).to_le_bytes());
        v[64] = wide.len() as u8;
        v[65] = space;
        v.extend(wide.iter().flat_map(|c| c.to_le_bytes()));
        attr(FILE_NAME, &v)
    }
    fn record(flags: u16, owner: u64, attrs: &[Vec<u8>]) -> Vec<u8> {
        let mut r = vec![0u8; REC];
        r[..4].copy_from_slice(b"FILE");
        r[4] = 48;
        r[6] = 3;
        r[20] = 56;
        r[22..24].copy_from_slice(&flags.to_le_bytes());
        r[32..40].copy_from_slice(&owner.to_le_bytes());
        let mut body = attrs.concat();
        body.extend(END.to_le_bytes());
        r[56..56 + body.len()].copy_from_slice(&body);
        r[48..50].copy_from_slice(&[0xab, 0xcd]);
        for i in 1..3 {
            let (a, b) = (r[i * 512 - 2], r[i * 512 - 1]);
            r[48 + i * 2] = a;
            r[49 + i * 2] = b;
            r[i * 512 - 2..i * 512].copy_from_slice(&[0xab, 0xcd]);
        }
        r
    }

    /// MFT가 두 조각이고 둘째 조각의 위치는 다른 항목에 적힌 작은 드라이브.
    pub fn disk() -> Vec<u8> {
        let records = 32usize;
        let size = (records * REC) as u64;
        // 첫 조각은 4번부터 7클러스터, 둘째 조각은 2번 클러스터 하나.
        let list = {
            let mut l = Vec::new();
            for (vcn, no) in [(0u64, 0u64), (7, 15)] {
                let mut e = vec![0u8; 32];
                e[..4].copy_from_slice(&DATA.to_le_bytes());
                e[4] = 32;
                e[8..16].copy_from_slice(&vcn.to_le_bytes());
                e[16..24].copy_from_slice(&(no | 1 << 48).to_le_bytes());
                l.extend(e);
            }
            l
        };
        let mut recs = vec![vec![0u8; REC]; records];
        recs[0] = record(1, 0, &[
            attr(ATTR_LIST, &list),
            name(5, 3, "$MFT"),
            spread(DATA, 0, size, &[0x11, 7, 4, 0]),
        ]);
        recs[5] = record(3, 0, &[name(5, 3, ".")]);
        recs[15] = record(1, 1 << 48, &[spread(DATA, 7, 0, &[0x11, 1, 2, 0])]);
        // 0번의 나머지 항목이므로 번호 0을 가리킨다.
        recs[24] = record(3, 0, &[name(5, 2, "DOWNLO~1"), name(5, 1, "다운로드")]);
        recs[25] = record(1, 0, &[name(24, 3, "작은.txt"), attr(DATA, b"hello")]);
        // 크기가 다른 항목에 적힌 파일.
        recs[26] = record(1, 0, &[name(24, 3, "big.iso")]);
        recs[29] = record(1, 26 | 1 << 48, &[spread(DATA, 0, 5 << 20, &[0x11, 1, 1, 0])]);
        recs[27] = record(0, 0, &[name(5, 3, "deleted"), attr(DATA, b"x")]);
        recs[30] = record(3, 0, &[name(5, 3, "sub")]);
        recs[31] = record(1, 0, &[name(30, 3, "a"), spread(DATA, 0, 2 << 20, &[0])]);

        let mut d = vec![0u8; CLUSTER * 12];
        d[3..11].copy_from_slice(b"NTFS    ");
        d[11..13].copy_from_slice(&512u16.to_le_bytes());
        d[13] = 8;
        d[48..56].copy_from_slice(&4u64.to_le_bytes());
        d[64] = (-10i8) as u8;
        for (i, r) in recs.iter().enumerate() {
            let at = if i < 28 { 4 * CLUSTER + i * REC } else { 2 * CLUSTER + (i - 28) * REC };
            d[at..at + REC].copy_from_slice(r);
        }
        d
    }

    pub fn table(disk: impl Read + Seek) -> io::Result<Table> {
        let mut wire = Vec::new();
        stream(Ok(disk), &mut wire)?;
        read_table(&mut Cursor::new(wire), |_| {})
    }

    #[test]
    fn reads_runs() {
        let r = runs(&[0x21, 0x18, 0x34, 0x56, 0x11, 0x05, 0xf0, 0x01, 0x02, 0], 0).unwrap();
        let want = [(0, Some(0x5634), 0x18), (0x18, Some(0x5624), 5), (0x1d, None, 2)];
        assert_eq!(r, want.map(|(vcn, lcn, len)| Run { vcn, lcn, len }));
        assert!(runs(&[0x21, 0x18], 0).is_none());
        assert!(runs(&[0x11, 1, 0xff, 0], 0).is_none());
    }

    #[test]
    fn reads_a_fragmented_drive() {
        let t = table(Cursor::new(disk())).unwrap();
        let kids = t.children();
        let names = |of: usize| -> Vec<(&str, u64)> {
            kids[of].iter().map(|i| &t.items[*i as usize]).map(|i| (&*i.name, i.size)).collect()
        };
        assert_eq!(names(5), [("다운로드", 0), ("sub", 0)]);
        assert_eq!(names(24), [("작은.txt", 5), ("big.iso", 5 << 20)]);
        assert_eq!(names(30), [("a", 2 << 20)]);
    }

    #[test]
    fn damaged_drives_are_errors_not_panics() {
        assert!(table(Cursor::new(vec![0u8; 8192])).is_err());
        let good = disk();
        for cut in [4096, CLUSTER * 4 + 100, CLUSTER * 6] {
            assert!(table(Cursor::new(good[..cut].to_vec())).is_err());
        }
        // 어느 바이트가 깨져도 멈추지 않는다.
        for at in (0..good.len()).step_by(7) {
            let mut d = good.clone();
            d[at] ^= 0xff;
            let _ = table(Cursor::new(d));
        }
    }

    #[test]
    fn only_the_helper_with_the_token_is_accepted() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let token = "a".repeat(TOKEN);
        let good = token.clone();
        let t = std::thread::spawn(move || {
            let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
            s.write_all("b".repeat(TOKEN).as_bytes()).unwrap();
            let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
            s.write_all(good.as_bytes()).unwrap();
            stream(Ok(Cursor::new(disk())), &mut s).unwrap();
        });
        let never = AtomicBool::new(false);
        let s = accept(&listener, &token, &never).unwrap().unwrap();
        let tables = receive_all(s, 1, &never, |_| {}).unwrap().unwrap();
        assert_eq!(tables[0].children()[5].len(), 2);
        t.join().unwrap();
        assert!(accept(&listener, &token, &AtomicBool::new(true)).unwrap().is_none());
        assert!(helper(&["C".into(), "1".into(), "short".into()]).is_none());
    }

    /// 이 PC의 C: 드라이브를 읽어 본다. 읽기만 하며, 관리자 권한이 없으면 열지 못했다고 알린다.
    #[test]
    #[ignore]
    fn real_drive_reads() {
        let disk = match std::fs::File::open(r"\\.\C:") {
            Ok(d) => d,
            Err(e) => return println!("not opened: {e}"),
        };
        let start = Instant::now();
        let t = table(disk).unwrap();
        let files = t.items.iter().filter(|i| i.used && !i.dir);
        let (n, size) = files.fold((0u64, 0u64), |(n, s), i| (n + 1, s + i.size));
        println!("{n} files, {size} bytes, {} ms", start.elapsed().as_millis());
    }

    #[test]
    fn knows_drive_roots() {
        let got = [r"c:\", "D:", r"C:\Users", "/", "", "é:"].map(drive_letter);
        assert_eq!(got, [Some('C'), Some('D'), None, None, None, None]);
    }
}
