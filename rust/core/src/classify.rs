//! 패키지 내용으로 분류를 추정한다.

use std::collections::HashMap;
use std::sync::OnceLock;

use regex::Regex;

use crate::casp::parse_casp;
use crate::categories as cats;
use crate::dbpf::{DbpfError, Package};
use crate::pyos;

pub const T_CASP: u32 = 0x034AEECB;
pub const T_OBJD: u32 = 0xC0DB5AE7;
pub const T_COBJ: u32 = 0x319E4F1D;
pub const T_TONE: u32 = 0x0354796A;
pub const T_SMOD: u32 = 0xC5F6763E;
pub const T_CPRE: u32 = 0xEAA32ADD;
pub const T_CLIP: u32 = 0x6B20C4F3;
pub const T_SIMDATA: u32 = 0x545AC67A;

pub static T_BUILD: &[(u32, &str)] = &[
    (0xD5F0F921, "bb.build.walls"),
    (0xB4F762C9, "bb.build.floors"),
    (0xB0311D0F, "bb.build.roofs"),
    (0xF1EDBD86, "bb.build.roofs"),
    (0x9A20CD1C, "bb.build.stairs"),
    (0x1C1CF1F7, "bb.build.stairs"),
    (0x1D6DF1CF, "bb.build.columns"),
    (0x0418FE2A, "bb.build.fences"),
    (0x2FAE983E, "bb.build.misc"),
    (0xEBCBB16C, "bb.build.misc"),
];

static OBJ_KEYWORDS: &[(&str, &str)] = &[
    (r"door|gate", "bb.build.doors"),
    (r"window|arch", "bb.build.windows"),
    (r"stair|rail", "bb.build.stairs"),
    (r"column|pillar", "bb.build.columns"),
    (r"fence", "bb.build.fences"),
    (r"chair|sofa|couch|stool|bench|seat|loveseat|armchair", "bb.buy.seating"),
    (r"bed|crib|mattress", "bb.buy.beds"),
    (r"table|desk|counter|island|nightstand|dresser", "bb.buy.surfaces"),
    (r"shelf|shelves|cabinet|bookcase|wardrobe|closet|storage|drawer", "bb.buy.storage"),
    (r"fridge|stove|oven|microwave|dishwasher|coffee ?maker|toaster|kitchen", "bb.buy.appliances"),
    (r"\btv\b|television|computer|pc|laptop|stereo|speaker|console|phone", "bb.buy.electronics"),
    (r"toilet|shower|bath|tub|sink|vanity", "bb.buy.plumbing"),
    (r"lamp|light|chandelier|sconce|candle|neon", "bb.buy.lighting"),
    (r"plant|flower|tree|bush|cactus|succulent|vase", "bb.buy.plants"),
    (r"toy|kid|toddler|baby|infant|nursery", "bb.buy.kids"),
    (r"easel|guitar|piano|instrument|gym|treadmill|chess", "bb.buy.activities"),
    (r"rug|curtain|frame|painting|poster|mirror|clutter|deco|pillow|clock|sculpture|wall ?art", "bb.buy.decor"),
];

pub const T_TEXTURES: [u32; 4] = [0x3453CF95, 0xBA856C78, 0x2BC04EDF, 0x00B2D882];

fn is_referenced(t: u32) -> bool {
    matches!(t, T_CASP | T_OBJD | T_COBJ | T_TONE | T_SMOD | T_CPRE) || T_BUILD.iter().any(|(b, _)| *b == t)
}

/// 다른 파일(트레이 등)이 참조할 수 있는 리소스 인스턴스 ID 목록.
pub fn resource_ids(path: &str) -> Vec<u64> {
    match Package::open(path) {
        Ok(pk) => resource_ids_of(&pk),
        Err(_) => Vec::new(),
    }
}

pub fn resource_ids_of(pk: &Package) -> Vec<u64> {
    pk.entries.iter().filter(|e| is_referenced(e.type_) && e.instance > 0xFFFF_FFFF).map(|e| e.instance).collect()
}

/// 패키지 안에서 가장 큰 텍스처의 (가로, 세로).
pub fn texture_size(path: &str) -> Option<(u32, u32)> {
    let mut pk = Package::open(path).ok()?;
    texture_size_of(&mut pk)
}

pub fn texture_size_of(pk: &mut Package) -> Option<(u32, u32)> {
    let mut textures: Vec<_> = pk.entries.iter().filter(|e| T_TEXTURES.contains(&e.type_)).copied().collect();
    textures.sort_by(|a, b| b.mem_size.cmp(&a.mem_size));
    textures.truncate(3);
    let mut best: Option<(u32, u32)> = None;
    for e in textures {
        let head = match pk.read_head(&e, 24) {
            Ok(h) => h,
            Err(_) => continue,
        };
        let le32 = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        let le16 = |at: usize| u16::from_le_bytes([head[at], head[at + 1]]) as u32;
        let (w, h);
        if head.len() >= 20 && &head[..4] == b"DDS " {
            h = le32(12);
            w = le32(16);
        } else if head.len() >= 12 && (&head[4..8] == b"RLE2" || &head[4..8] == b"RLES") {
            w = le16(8);
            h = le16(10);
        } else if head.len() >= 12 && &head[..4] == b"LRLE" {
            w = le16(8);
            h = le16(10);
        } else {
            continue;
        }
        if best.map_or(true, |b| (w as u64) * (h as u64) > (b.0 as u64) * (b.1 as u64)) {
            best = Some((w, h));
        }
    }
    best
}

pub fn is_hq(size: Option<(u32, u32)>) -> bool {
    match size {
        Some((w, h)) => w.max(h) >= 4096 || w.min(h) >= 2048,
        None => false,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Classification {
    pub category: String,
    pub confidence: f64,
    pub reason: String,
    pub casp_names: Vec<String>,
    pub casp_instances: Vec<u64>,
    pub object_instances: Vec<u64>,
    pub resource_count: usize,
    pub error: Option<String>,
}

impl Classification {
    fn new(category: &str, confidence: f64, reason: impl Into<String>, resource_count: usize) -> Self {
        Classification {
            category: category.to_string(),
            confidence,
            reason: reason.into(),
            casp_names: Vec::new(),
            casp_instances: Vec::new(),
            object_instances: Vec::new(),
            resource_count,
            error: None,
        }
    }
}

fn obj_patterns() -> &'static Vec<(Regex, &'static str)> {
    static P: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    P.get_or_init(|| OBJ_KEYWORDS.iter().map(|(p, k)| (Regex::new(p).unwrap(), *k)).collect())
}

fn guess_object(name: &str) -> &'static str {
    let low = name.to_lowercase();
    for (rx, key) in obj_patterns() {
        if rx.is_match(&low) {
            return key;
        }
    }
    "bb.buy.misc"
}

fn looks_like_tuning(pk: &mut Package, limit: usize) -> bool {
    let mut checked = 0;
    let entries = pk.entries.clone();
    for e in entries {
        if e.mem_size > 2_000_000 {
            continue;
        }
        let data = match pk.read(&e) {
            Ok(d) => d,
            Err(_) => continue,
        };
        let head = &data[..data.len().min(64)];
        let skip = head.iter().position(|b| !matches!(b, 0xEF | 0xBB | 0xBF | b' ' | b'\r' | b'\n' | b'\t')).unwrap_or(head.len());
        let head = &head[skip..];
        if head.starts_with(b"<?xml") || head.starts_with(b"<I ") || head.starts_with(b"<M ") {
            return true;
        }
        checked += 1;
        if checked >= limit {
            break;
        }
    }
    false
}

/// 삽입 순서를 기억하는 카운터 (`collections.Counter.most_common` 의 동률 순서와 같게).
struct Counter<K> {
    items: Vec<(K, usize)>,
}

impl<K: PartialEq + Clone> Counter<K> {
    fn new() -> Self {
        Counter { items: Vec::new() }
    }

    fn add(&mut self, k: K) {
        if let Some(e) = self.items.iter_mut().find(|(x, _)| *x == k) {
            e.1 += 1;
        } else {
            self.items.push((k, 1));
        }
    }

    fn most_common(&self) -> Vec<(K, usize)> {
        let mut v = self.items.clone();
        v.sort_by(|a, b| b.1.cmp(&a.1));
        v
    }

    fn total(&self) -> usize {
        self.items.iter().map(|x| x.1).sum()
    }
}

pub fn classify_package(path: &str) -> Classification {
    match Package::open(path) {
        Ok(mut pk) => classify_open(&mut pk),
        Err(ex) => classify_failed(&ex),
    }
}

pub fn classify_failed(ex: &DbpfError) -> Classification {
    let mut c = Classification::new(cats::UNSORTED, 0.0, format!("읽기 실패: {ex}"), 0);
    c.error = Some(ex.to_string());
    c
}

/// 이름과 리소스 구성만 보고 정하는 특별 규칙이 바뀌면 올린다 (이미 스캔한 파일도 다시 판정한다).
pub const RULES_VERSION: i64 = 2;

const T_STBL: u32 = 0x220557DA;
/// 문자열표 인스턴스 맨 앞 바이트의 언어 번호: 한국어.
const LANG_KOREAN: u64 = 0x0D;

/// 이름을 단어로 자른다: 기호·공백과 소문자→대문자 경계에서 끊고 소문자로 바꾼다.
fn name_words(name: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for ch in name.chars() {
        if !ch.is_alphanumeric() {
            if !cur.is_empty() {
                words.push(std::mem::take(&mut cur));
            }
            prev_lower = false;
            continue;
        }
        if ch.is_uppercase() && prev_lower && !cur.is_empty() {
            words.push(std::mem::take(&mut cur));
        }
        prev_lower = ch.is_lowercase();
        cur.extend(ch.to_lowercase());
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    words
}

fn is_cc_type(t: u32) -> bool {
    matches!(t, T_CASP | T_OBJD | T_COBJ | T_TONE | T_SMOD | T_CPRE) || T_BUILD.iter().any(|(b, _)| *b == t)
}

/// 제작자 안내나 모드 내용을 보고 직접 정한 오버레이 모드: (이름 앞부분, 판정 근거).
/// 이름은 대소문자를 무시하고 글자·숫자만 남겨 비교한다 (`[PonY] No more random` → `ponynomorerandom`).
const MANUAL_OVERRIDES: &[(&str, &str)] = &[
    // 게임 문자열과 다른 CC 의 문자열을 한국어로 덮어쓴다.
    ("wamtik", "한글화 모드 (WAMTIK)"),
    // 게임 글꼴을 바꾸는 한글 폰트.
    ("suitefont", "폰트 교체 (suitefont)"),
    // 게임 기본 피어싱이 무작위로 붙지 않게 원본 CAS 파츠를 덮어쓴다.
    ("ponynomorerandom", "게임 기본 CAS 덮어쓰기 (PonY)"),
    // 게임 텍스처·월드·계절 튜닝을 고치는 그래픽·계절 수정 모음.
    ("lunarbritney", "그래픽·계절 수정 (LunarBritney)"),
    // 게임 무작위 이름 목록을 한국어 이름으로 바꾼다.
    ("friedgilrandomnamekorean", "한글 이름 번역 (FriedGil)"),
];

/// 파일 이름·리소스 구성만으로 오버레이로 보내는 규칙. (분류, 판정 근거, 확신도)
/// - 직접 정한 오버레이 모드 (MANUAL_OVERRIDES)
/// - 리소스 80% 이상이 한국어 문자열표인 한글화 모드
/// - 이름에 한국어 단어와 번역 단어가 함께 있고 CAS·오브젝트·건축 리소스가 없는 한글화 모드
/// - 이름에 override / default replacement / 오버레이 / 오버라이드 가 있는 기본 대체 CC
pub fn special_rule(name: &str, entries: &[crate::dbpf::IndexEntry]) -> Option<(&'static str, String, f64)> {
    let lower = name.to_lowercase();
    let key: String = lower.chars().filter(|c| c.is_alphanumeric()).collect();
    if let Some((_, why)) = MANUAL_OVERRIDES.iter().find(|(prefix, _)| key.starts_with(prefix)) {
        return Some(("overrides", why.to_string(), 1.0));
    }
    let n = entries.len();
    let korean = entries.iter().filter(|e| e.type_ == T_STBL && e.instance >> 56 == LANG_KOREAN).count();
    if n > 0 && korean * 10 >= n * 8 {
        return Some(("overrides", format!("한글화 모드 (한국어 문자열표 {korean}개)"), 1.0));
    }
    let words = name_words(name);
    let has = |w: &[&str]| words.iter().any(|x| w.contains(&x.as_str()));
    let pair = |a: &str, b: &[&str]| words.windows(2).any(|p| p[0] == a && b.contains(&p[1].as_str()));
    let korean_word = has(&["kor", "kr"]) || pair("ko", &["kr"]) || lower.contains("한글") || lower.contains("한국어");
    let translate_word = has(&["translation", "translations", "translate", "translated", "localization", "localisation"])
        || ["번역", "한글화", "패치"].iter().any(|w| lower.contains(w));
    if korean_word && translate_word && !entries.iter().any(|e| is_cc_type(e.type_)) {
        return Some(("overrides", "한글화 모드 (이름)".into(), 0.9));
    }
    let replacement = ["replacement", "replacements"];
    if has(&["override", "overrides", "defaultreplacement", "defaultreplacements"])
        || pair("default", &replacement)
        || lower.contains("오버레이")
        || lower.contains("오버라이드")
    {
        return Some(("overrides", "오버레이 (파일 이름)".into(), 0.95));
    }
    None
}

pub fn classify_open(pk: &mut Package) -> Classification {
    let mut c = classify_content(pk);
    let name = pyos::splitext(&pyos::basename(&pk.path)).0;
    if let Some((cat, why, conf)) = special_rule(&name, &pk.entries) {
        c.category = cat.to_string();
        c.reason = why;
        c.confidence = conf;
    }
    c
}

fn classify_content(pk: &mut Package) -> Classification {
    let name = pyos::splitext(&pyos::basename(&pk.path)).0;
    let mut types: HashMap<u32, usize> = HashMap::new();
    for e in &pk.entries {
        *types.entry(e.type_).or_insert(0) += 1;
    }
    let count = |t: u32| types.get(&t).copied().unwrap_or(0);
    let n_entries = pk.entries.len();
    let mut result = Classification::new(cats::UNSORTED, 0.0, "알 수 없는 구성", n_entries);

    if count(T_CASP) > 0 {
        let mut per_cat: Counter<&'static str> = Counter::new();
        let mut bt_seen: Counter<i32> = Counter::new();
        let mut parsed = 0;
        let casps: Vec<_> = pk.entries.iter().filter(|e| e.type_ == T_CASP).copied().collect();
        for e in casps {
            let info = match pk.read(&e) {
                Ok(data) => parse_casp(&data),
                Err(_) => None,
            };
            let Some(info) = info else { continue };
            parsed += 1;
            per_cat.add(cats::category_for_body_type(info.body_type));
            bt_seen.add(info.body_type);
            result.casp_instances.push(e.instance);
            if !info.name.is_empty() && result.casp_names.len() < 5 {
                result.casp_names.push(info.name);
            }
        }
        if !per_cat.items.is_empty() {
            let common = per_cat.most_common();
            let (cat, n) = common[0];
            result.category = cat.to_string();
            result.confidence =
                if common.len() > 1 { 0.95 * n as f64 / per_cat.total() as f64 } else { 0.98 };
            let bts: Vec<String> =
                bt_seen.most_common().iter().take(3).map(|(bt, c)| format!("{bt}×{c}")).collect();
            result.reason = format!("CAS 파츠 {parsed}개, BodyType {}", bts.join(", "));
            if common.len() > 1 {
                let others: Vec<String> = common.iter().skip(1).take(2).map(|(k, _)| cats::label(k)).collect();
                result.reason += &format!(" (섞임: {})", others.join(", "));
            }
            return result;
        }
        result.reason = format!("CAS 파츠 {}개 (형식 해석 실패)", count(T_CASP));
        result.category = "cas.other".to_string();
        result.confidence = 0.5;
        return result;
    }

    if count(T_OBJD) > 0 || count(T_COBJ) > 0 {
        result.object_instances = pk.entries.iter().filter(|e| e.type_ == T_OBJD).map(|e| e.instance).collect();
        let cat = guess_object(&name);
        result.category = cat.to_string();
        result.confidence = if cat != "bb.buy.misc" { 0.6 } else { 0.5 };
        result.reason =
            format!("오브젝트 {}개 (세부 분류는 파일 이름 기준)", count(T_OBJD).max(count(T_COBJ)));
        return result;
    }

    for (t, key) in T_BUILD {
        if count(*t) > 0 {
            result.category = key.to_string();
            result.confidence = 0.9;
            result.reason = format!("건축 리소스 0x{t:08X}");
            return result;
        }
    }

    if count(T_TONE) > 0 {
        return Classification::new("cas.skin", 0.95, "스킨톤(TONE)", n_entries);
    }
    if count(T_SMOD) > 0 {
        return Classification::new("cas.sliders", 0.9, format!("슬라이더(SMOD) {}개", count(T_SMOD)), n_entries);
    }
    if count(T_CPRE) > 0 {
        return Classification::new("cas.presets", 0.85, "CAS 프리셋", n_entries);
    }
    if count(T_CLIP) > 0 {
        return Classification::new("animations", 0.85, format!("애니메이션 클립 {}개", count(T_CLIP)), n_entries);
    }
    if count(T_SIMDATA) > 0 || looks_like_tuning(pk, 12) {
        return Classification::new("tuning", 0.8, "튜닝 XML / SimData", n_entries);
    }
    result
}

#[cfg(test)]
mod rule_tests {
    use super::*;
    use crate::dbpf::IndexEntry as Entry;

    fn ent(type_: u32, instance: u64) -> Entry {
        Entry { type_, group: 0, instance, offset: 0, file_size: 0, mem_size: 0, compression: 0 }
    }

    #[test]
    fn special_rules() {
        let stbl_ko: Vec<Entry> = (0..9).map(|i| ent(T_STBL, (0x0D << 56) | i)).chain([ent(0x0333406C, 1)]).collect();
        let tuning = vec![ent(0x0333406C, 1), ent(T_SIMDATA, 2)];
        let cas = vec![ent(T_CASP, 1), ent(0x3453CF95, 2)];
        let cat = |n: &str, e: &[Entry]| special_rule(n, e).map(|r| r.0);
        assert_eq!(cat("!WAMTIK-V97.8R-FF", &[]), Some("overrides"));
        assert_eq!(cat("아무 이름", &stbl_ko), Some("overrides"));
        // 여러 언어 문자열표를 고루 가진 일반 모드는 아니다
        let multi: Vec<Entry> = (0..18u64).map(|l| ent(T_STBL, l << 56)).collect();
        assert_eq!(cat("LSB_Cheat_ModifyCareerOutfit", &multi), None);
        assert_eq!(cat("MCCC_KOR_Translation", &tuning), Some("overrides"));
        assert_eq!(cat("WW-ko_KR-translation", &tuning), Some("overrides"));
        assert_eq!(cat("Some Mod 한글화", &tuning), Some("overrides"));
        // korean 은 한국어 단어로 보지 않는다 (FriedGil 은 직접 정한 규칙으로 잡는다)
        assert_eq!(cat("Other_Random_Name_Korean_Translation", &tuning), None);
        assert_eq!(cat("FriedGil_Random_Name_Korean_Translation", &tuning), Some("overrides"));
        // 직접 정한 오버레이 모드
        assert_eq!(cat("suitefont_v3.2", &[]), Some("overrides"));
        assert_eq!(cat("[PonY] No more random cow nose piercing", &cas), Some("overrides"));
        assert_eq!(cat("LunarBritney_SeasonsFix_ASSETS_CORE", &[]), Some("overrides"));
        assert_eq!(cat("Pony_Hair", &cas), None);
        // 한국어 단어만 있고 번역 단어가 없으면 아니다
        assert_eq!(cat("KOR_food_mod", &tuning), None);
        // CAS 는 한글화로 보지 않는다
        assert_eq!(cat("Kor_Translation_Hair", &cas), None);
        assert_eq!(cat("Korra_Hair_Translation", &tuning), None);
        // 오버레이 이름
        assert_eq!(cat("LunarBritney_Override_Sky", &cas), Some("overrides"));
        assert_eq!(cat("EyeDefaultReplacement", &cas), Some("overrides"));
        assert_eq!(cat("eyes default replacements v2", &cas), Some("overrides"));
        assert_eq!(cat("눈 오버레이", &cas), Some("overrides"));
        assert_eq!(cat("Overridden_hair", &cas), None);
        assert_eq!(cat("Default Hair", &cas), None);
    }
}
