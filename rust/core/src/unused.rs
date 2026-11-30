//! 도구 › 안 쓰는 CC 정리: 트레이와 세이브에서 쓰이는 CC 를 찾고, 쓰이지 않는 심 생성·건축/구매 CC 를 고른다.
//! (Python 판에는 없는 기능)
//!
//! 쓰임 판단은 트레이 화면의 "쓰는 CC" 와 같은 방식이다. 트레이·세이브 파일 안에서 리소스 ID 일 수 있는
//! 값을 모두 꺼내 라이브러리의 리소스 ID 표(res_ids)와 맞춘다.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use parking_lot::Mutex;
use rayon::prelude::*;

use crate::categories;
use crate::db::Item;
use crate::dbpf::Package;
use crate::error::Result;
use crate::library::{io_pool, Library, Progress};
use crate::proto::{lazy_fields, LVal};
use crate::{pyos, saves, tray};

const T_SAVE_DATA: u32 = 0x0000_000D;
/// 정리 대상 분류 묶음: 심 생성, 건축/구매.
pub const GROUPS: [&str; 2] = ["cas", "bb"];

/// 한 CC 가 쓰이는 곳.
#[derive(Debug, Clone, Default)]
pub struct Usage {
    pub trays: BTreeSet<String>,                 // 트레이 항목 이름
    pub save_sims: BTreeMap<String, BTreeSet<String>>, // 세이브 이름 → 그 CC 를 쓰는 심 이름
    pub save_other: BTreeSet<String>,            // 심 기록 밖(부지 등)에서 찾은 세이브 이름
}

impl Usage {
    /// 화면에 보여 줄 짧은 설명들. 예: "트레이: 김미설", "세이브 Slot_00000002: 심 437명 (김미설, …)"
    pub fn sources(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !self.trays.is_empty() {
            out.push(format!("트레이: {}", self.trays.iter().cloned().collect::<Vec<_>>().join(", ")));
        }
        let mut names: BTreeSet<&String> = self.save_sims.keys().collect();
        names.extend(self.save_other.iter());
        // 내용이 같은 세이브(예: 같은 게임의 슬롯 두 개)는 한 줄로 묶는다.
        let mut lines: Vec<(String, Vec<&String>)> = Vec::new();
        for save in names {
            let mut parts = Vec::new();
            if let Some(sims) = self.save_sims.get(save) {
                let shown: Vec<&str> = sims.iter().take(3).map(|s| s.as_str()).collect();
                let more = if sims.len() > 3 { ", …" } else { "" };
                parts.push(format!("심 {}명 ({}{more})", sims.len(), shown.join(", ")));
            }
            if self.save_other.contains(save) {
                parts.push("부지·물건".to_string());
            }
            let text = parts.join(" · ");
            match lines.iter_mut().find(|(t, _)| *t == text) {
                Some((_, saves)) => saves.push(save),
                None => lines.push((text, vec![save])),
            }
        }
        for (text, saves) in lines {
            let saves: Vec<&str> = saves.iter().map(|s| s.as_str()).collect();
            out.push(format!("세이브 {}: {text}", saves.join(", ")));
        }
        out
    }
}

#[derive(Debug, Default)]
pub struct Report {
    pub trays: usize,
    pub saves: Vec<String>,
    pub errors: Vec<String>,
    pub used: Vec<(Item, Vec<String>)>,
    pub unused: Vec<Item>,
}

fn report(progress: &mut Progress, done: usize, total: usize, what: &str) {
    if let Some(p) = progress.as_deref_mut() {
        p(done, total, what);
    }
}

fn save_label(path: &str) -> String {
    let base = pyos::basename(path);
    base.strip_suffix(".save").unwrap_or(&base).to_string()
}

fn is_image(data: &[u8]) -> bool {
    data.starts_with(&[0xFF, 0xD8, 0xFF]) || data.starts_with(b"\x89PNG")
}

/// 세이브 데이터(0x0D)의 심 기록(6번 칸)을 심별로 나눠 훑는다. 해석하지 못하면 None.
fn sims_in_save_data(data: &[u8], id_map: &HashMap<u64, HashSet<String>>) -> Option<(Vec<(String, Vec<String>)>, Vec<String>)> {
    let mut sims = Vec::new();
    let mut other = Vec::new();
    for f in lazy_fields(data) {
        let (n, _wt, v) = f.ok()?;
        let LVal::Bytes(b) = v else { continue };
        let hits: Vec<String> =
            tray::matching_ids(b, id_map).into_iter().flat_map(|s| s.iter().cloned()).collect();
        if hits.is_empty() {
            continue;
        }
        if n == 6 {
            let (mut first, mut last) = (String::new(), String::new());
            for g in lazy_fields(b) {
                let Ok((fnum, _w, x)) = g else { break };
                match (fnum, x) {
                    (5, LVal::Bytes(s)) => first = String::from_utf8_lossy(s).into_owned(),
                    (6, LVal::Bytes(s)) => last = String::from_utf8_lossy(s).into_owned(),
                    _ => {}
                }
            }
            let name = format!("{last} {first}").trim().to_string();
            sims.push((if name.is_empty() { "(이름 없음)".to_string() } else { name }, hits));
        } else {
            other.extend(hits);
        }
    }
    Some((sims, other))
}

/// 세이브 안의 썸네일 그림 리소스 (JPEG). CC 를 가리키지 않으므로 풀지 않고 건너뛴다.
const SAVE_IMAGE_TYPES: [u32; 5] = [0x0F, 0x10, 0x12, 0x13, 0x15];

/// 세이브 하나를 훑어 쓰임을 `usage` 에 더한다. 읽지 못한 리소스 수를 돌려준다.
/// 심 정보가 든 세이브 데이터(0x0D)를 읽지 못하면 오류: 그 세이브의 결과를 믿을 수 없다.
fn scan_save(path: &str, id_map: &HashMap<u64, HashSet<String>>, usage: &Mutex<HashMap<String, Usage>>) -> Result<usize> {
    let label = save_label(path);
    let pk = Package::open(path).map_err(|e| crate::Error::msg(format!("{label}: {e}")))?;
    let entries: Vec<_> = pk.entries.iter().filter(|e| !SAVE_IMAGE_TYPES.contains(&e.type_)).copied().collect();
    drop(pk);
    if !entries.iter().any(|e| e.type_ == T_SAVE_DATA) {
        return Err(crate::Error::msg(format!("{label}: 세이브 데이터가 없습니다.")));
    }
    // 리소스를 스레드 수만큼 나눠 각 스레드가 자기 파일 핸들로 읽는다 (부지 데이터가 크고 압축돼 있어 풀기가 대부분의 시간).
    let per = entries.len().div_ceil(io_pool().current_num_threads() * 2).max(8);
    let chunks: Vec<&[_]> = entries.chunks(per).collect();
    let failed = Mutex::new(None::<String>);
    let unread = std::sync::atomic::AtomicUsize::new(0);
    io_pool().install(|| {
        chunks.par_iter().for_each(|chunk| {
            let mut pk = match Package::open(path) {
                Ok(p) => p,
                Err(e) => {
                    *failed.lock() = Some(format!("{label}: {e}"));
                    return;
                }
            };
            for e in chunk.iter() {
                let data = match pk.read(e) {
                    Ok(d) => d,
                    Err(err) => {
                        if e.type_ == T_SAVE_DATA {
                            *failed.lock() = Some(format!("{label}: 심 정보가 든 세이브 데이터를 읽지 못했습니다 ({err})"));
                        }
                        unread.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        continue;
                    }
                };
                if is_image(&data) {
                    continue;
                }
                if e.type_ == T_SAVE_DATA {
                    if let Some((sims, other)) = sims_in_save_data(&data, id_map) {
                        let mut u = usage.lock();
                        for (sim, fps) in sims {
                            for fp in fps {
                                u.entry(fp).or_default().save_sims.entry(label.clone()).or_default().insert(sim.clone());
                            }
                        }
                        for fp in other {
                            u.entry(fp).or_default().save_other.insert(label.clone());
                        }
                        continue;
                    }
                }
                let hits: Vec<String> =
                    tray::matching_ids(&data, id_map).into_iter().flat_map(|s| s.iter().cloned()).collect();
                if !hits.is_empty() {
                    let mut u = usage.lock();
                    for fp in hits {
                        u.entry(fp).or_default().save_other.insert(label.clone());
                    }
                }
            }
        });
    });
    match failed.into_inner() {
        Some(msg) => Err(crate::Error::msg(msg)),
        None => Ok(unread.into_inner()),
    }
}

/// 무엇을 살펴볼지.
#[derive(Debug, Clone)]
pub struct Options {
    pub trays: bool,
    pub saves: bool,
    /// 살펴볼 트레이 항목 키. None 이면 모든 트레이.
    pub tray_keys: Option<HashSet<String>>,
    /// 살펴볼 세이브 파일 이름(예: "Slot_00000002.save"). None 이면 모든 세이브.
    pub save_names: Option<HashSet<String>>,
}

impl Default for Options {
    fn default() -> Self {
        Options { trays: true, saves: true, tray_keys: None, save_names: None }
    }
}

/// 트레이(전체 또는 고른 항목)와 세이브(`Slot_*.save`, 백업 제외)를 훑어 결과를 돌려준다.
pub fn scan(lib: &Library, opts: &Options, mut progress: Progress) -> Result<Report> {
    let sims_dir = lib.sims_dir();
    let id_map = lib.db.res_id_map()?;
    let trays: Vec<tray::TrayEntry> = if opts.trays {
        tray::load_tray(&pyos::join(&sims_dir, "Tray"))
            .into_iter()
            .filter(|e| opts.tray_keys.as_ref().map_or(true, |k| k.contains(&e.key)))
            .collect()
    } else {
        Vec::new()
    };
    let save_paths: Vec<String> = if opts.saves {
        saves::save_files(&pyos::join(&sims_dir, "saves"))
            .into_iter()
            .filter(|p| opts.save_names.as_ref().map_or(true, |n| n.contains(&pyos::basename(p))))
            .collect()
    } else {
        Vec::new()
    };
    let total = trays.len() + save_paths.len();
    let mut rep = Report { trays: trays.len(), ..Default::default() };
    let usage: Mutex<HashMap<String, Usage>> = Mutex::new(HashMap::new());

    for (i, e) in trays.iter().enumerate() {
        report(&mut progress, i, total, &format!("트레이: {}", e.name));
        for path in e.data_files() {
            let Ok(data) = std::fs::read(&path) else { continue };
            let hits: Vec<String> =
                tray::matching_ids(&data, &id_map).into_iter().flat_map(|s| s.iter().cloned()).collect();
            let mut u = usage.lock();
            for fp in hits {
                u.entry(fp).or_default().trays.insert(e.name.clone());
            }
        }
    }
    for (i, path) in save_paths.iter().enumerate() {
        report(&mut progress, trays.len() + i, total, &format!("세이브: {}", save_label(path)));
        match scan_save(path, &id_map, &usage) {
            Ok(unread) => {
                if unread > 0 {
                    rep.errors.push(format!("{}: 세이브 안의 데이터 {unread}개를 읽지 못했습니다.", save_label(path)));
                }
                rep.saves.push(save_label(path));
            }
            Err(e) => rep.errors.push(e.to_string()),
        }
    }
    report(&mut progress, total, total, "");

    let usage = usage.into_inner();
    // 자기 리소스 ID 가 없는 CC(게임 원본 아이템을 숨기거나 바꾸는 CC)는 넣어 두기만 해도 게임 전체에 적용되므로 뺀다.
    let has_ids: HashSet<&str> = id_map.values().flat_map(|s| s.iter().map(|x| x.as_str())).collect();
    let mut items: Vec<Item> = lib
        .items()?
        .into_iter()
        .filter(|it| {
            it.kind == "package"
                && it.status != "quarantine"
                && it.category != "cas.presets"   // 프리셋은 적용한 뒤 기록이 남지 않아 쓰는지 알 수 없다
                && GROUPS.contains(&categories::group_of(&it.category))
                && has_ids.contains(it.fingerprint.as_str())
        })
        .collect();
    items.sort_by(|a, b| (&a.category, a.name.to_lowercase()).cmp(&(&b.category, b.name.to_lowercase())));
    for it in items {
        match usage.get(&it.fingerprint) {
            Some(u) => {
                let src = u.sources();
                rep.used.push((it, src));
            }
            None => rep.unused.push(it),
        }
    }
    Ok(rep)
}
