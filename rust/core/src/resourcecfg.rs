//! `Mods/Resource.cfg` 와 `Options.ini` 읽기·쓰기.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use indexmap::IndexMap;
use regex::Regex;

use crate::error::Result;
use crate::pyos;

pub const MAX_DEPTH: i64 = 5;

#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub priority: i64,
    pub folder: String,
    pub depth: i64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ResourceCfg {
    pub rules: Vec<Rule>,
    pub extra: Vec<(i64, String)>,
}

fn rx(cell: &'static OnceLock<Regex>, pat: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pat).unwrap())
}

impl ResourceCfg {
    pub fn default_cfg() -> Self {
        ResourceCfg {
            rules: vec![
                Rule { priority: 1000, folder: "00_Overrides".into(), depth: 4 },
                Rule { priority: 500, folder: "".into(), depth: 4 },
            ],
            extra: Vec::new(),
        }
    }

    pub fn parse(text: &str) -> Self {
        static PRIO: OnceLock<Regex> = OnceLock::new();
        static PACKED: OnceLock<Regex> = OnceLock::new();
        static GLOB: OnceLock<Regex> = OnceLock::new();
        let prio = rx(&PRIO, r"(?i)^priority\s+(-?[0-9]+)$");
        let packed = rx(&PACKED, r"(?i)^packedfile\s+(.+)$");
        let glob_rx = rx(&GLOB, r"(?i)^(.*?)((?:\*\\)*)\*\.package$");

        let mut cfg = ResourceCfg::default();
        let mut priority: i64 = 0;
        let mut groups: IndexMap<(i64, String), Vec<i64>> = IndexMap::new();
        for raw in pyos::splitlines(text) {
            let line = raw.trim();
            if line.is_empty() {
                continue;
            }
            if let Some(m) = prio.captures(line) {
                if let Ok(p) = m[1].parse::<i64>() {
                    priority = p;
                    continue;
                }
            }
            if let Some(m) = packed.captures(line) {
                let glob = m[1].trim().replace('/', "\\");
                if let Some(gm) = glob_rx.captures(&glob) {
                    let folder = gm[1].trim_end_matches('\\').to_string();
                    if !folder.contains('*') {
                        let depth = gm[2].matches("*\\").count() as i64;
                        groups.entry((priority, folder)).or_default().push(depth);
                        continue;
                    }
                }
            }
            cfg.extra.push((priority, line.to_string()));
        }
        for ((pr, folder), depths) in groups {
            cfg.rules.push(Rule { priority: pr, folder, depth: depths.into_iter().max().unwrap_or(0) });
        }
        cfg
    }

    pub fn render(&self) -> String {
        let mut out: Vec<String> = Vec::new();
        let prios: BTreeSet<i64> =
            self.rules.iter().map(|r| r.priority).chain(self.extra.iter().map(|e| e.0)).collect();
        for pr in prios.into_iter().rev() {
            out.push(format!("Priority {pr}"));
            for r in self.rules.iter().filter(|r| r.priority == pr) {
                let prefix = r.folder.replace('/', "\\");
                let prefix = prefix.trim_matches('\\');
                let prefix = if prefix.is_empty() { String::new() } else { format!("{prefix}\\") };
                for d in 0..=r.depth.min(MAX_DEPTH) {
                    out.push(format!("PackedFile {prefix}{}*.package", "*\\".repeat(d.max(0) as usize)));
                }
            }
            out.extend(self.extra.iter().filter(|e| e.0 == pr).map(|e| e.1.clone()));
            out.push(String::new());
        }
        out.join("\n").trim_end().to_string() + "\n"
    }
}

pub fn cfg_path(mods_dir: &str) -> String {
    pyos::join(mods_dir, "Resource.cfg")
}

fn read_text(path: &str, strip_bom: bool) -> Result<String> {
    let bytes = std::fs::read(path)?;
    let bytes = if strip_bom && bytes.starts_with(&[0xEF, 0xBB, 0xBF]) { &bytes[3..] } else { &bytes[..] };
    Ok(pyos::universal_newlines(&String::from_utf8_lossy(bytes)))
}

/// (설정, 원문). 파일이 없으면 기본값과 빈 문자열.
pub fn load(mods_dir: &str) -> Result<(ResourceCfg, String)> {
    let p = cfg_path(mods_dir);
    if !pyos::isfile(&p) {
        return Ok((ResourceCfg::default_cfg(), String::new()));
    }
    let text = read_text(&p, true)?;
    Ok((ResourceCfg::parse(&text), text))
}

/// 저장하고, 기존 파일이 있었다면 백업 경로를 돌려준다.
pub fn save(mods_dir: &str, cfg: &ResourceCfg) -> Result<Option<String>> {
    let p = cfg_path(mods_dir);
    let mut backup = None;
    if pyos::isfile(&p) {
        let bdir = pyos::join(&pyos::dirname(mods_dir), "S4CCM_Backups");
        pyos::makedirs(&bdir)?;
        let name = chrono::Local::now().format("Resource_%Y%m%d_%H%M%S.cfg").to_string();
        let b = pyos::join(&bdir, &name);
        std::fs::copy(&p, &b)?;
        backup = Some(b);
    }
    std::fs::write(&p, cfg.render().replace('\n', "\r\n"))?;
    Ok(backup)
}

/// 자동 정리한 폴더를 게임이 제대로 읽는지 본다: 오버레이 폴더 규칙이 Mods 전체 규칙보다 우선순위가 높고,
/// 두 규칙 모두 기본값 깊이 이상까지 읽어야 한다.
pub fn fits_organize(cfg: &ResourceCfg, overrides_folder: &str) -> bool {
    let want = ResourceCfg::default_cfg();
    let depth = |folder: &str| want.rules.iter().find(|r| r.folder.eq_ignore_ascii_case(folder)).map_or(0, |r| r.depth);
    let norm = |f: &str| f.replace('\\', "/").trim_matches('/').to_lowercase();
    let root = cfg.rules.iter().filter(|r| r.folder.trim().is_empty()).max_by_key(|r| r.depth);
    let ovr = cfg.rules.iter().filter(|r| norm(&r.folder) == norm(overrides_folder)).max_by_key(|r| r.depth);
    match (root, ovr) {
        (Some(root), Some(ovr)) => {
            root.depth >= depth("") && ovr.depth >= depth("00_Overrides") && ovr.priority > root.priority
        }
        _ => false,
    }
}

/// 자동 정리 뒤에 Resource.cfg 를 다시 써야 하는지 (파일은 건드리지 않는다).
pub fn needs_organize_change(mods_dir: &str, overrides_folder: &str) -> Result<bool> {
    let (cfg, text) = load(mods_dir)?;
    Ok(text.is_empty() || !fits_organize(&cfg, overrides_folder))
}

/// 자동 정리 뒤에 부른다. Resource.cfg 가 정리한 폴더를 제대로 읽지 못하면(파일이 없거나 오버레이 규칙이 없는 등)
/// 프로그램 기본값으로 다시 쓴다. 규칙 말고 다른 줄(DirectoryFiles 등)은 그대로 둔다.
/// 바꾸지 않았으면 None, 바꿨으면 Some(이전 파일 백업 경로. 원래 파일이 없었으면 None).
pub fn ensure_for_organize(mods_dir: &str, overrides_folder: &str) -> Result<Option<Option<String>>> {
    let (cfg, text) = load(mods_dir)?;
    if !text.is_empty() && fits_organize(&cfg, overrides_folder) {
        return Ok(None);
    }
    let mut new = ResourceCfg::default_cfg();
    for r in new.rules.iter_mut().filter(|r| !r.folder.is_empty()) {
        r.folder = overrides_folder.replace('\\', "/").trim_matches('/').to_string();
    }
    new.extra = cfg.extra;
    Ok(Some(save(mods_dir, &new)?))
}

pub fn read_options(sims_dir: &str) -> Result<IndexMap<String, String>> {
    let p = pyos::join(sims_dir, "Options.ini");
    let mut out = IndexMap::new();
    if !pyos::isfile(&p) {
        return Ok(out);
    }
    for line in read_text(&p, false)?.split('\n') {
        if let Some((k, v)) = line.split_once('=') {
            out.insert(k.trim().to_lowercase(), v.trim().to_string());
        }
    }
    Ok(out)
}

pub fn set_option(sims_dir: &str, key: &str, value: &str) -> Result<bool> {
    let p = pyos::join(sims_dir, "Options.ini");
    if !pyos::isfile(&p) {
        return Ok(false);
    }
    let text = read_text(&p, false)?;
    let mut lines: Vec<String> = text.split_inclusive('\n').map(|s| s.to_string()).collect();
    std::fs::copy(&p, format!("{p}.s4ccm.bak"))?;
    let mut found = false;
    for line in lines.iter_mut() {
        if let Some((k, _)) = line.split_once('=') {
            if k.trim().to_lowercase() == key {
                *line = format!("{key} = {value}\n");
                found = true;
            }
        }
    }
    if !found {
        let idx = lines.iter().position(|l| l.trim().to_lowercase() == "[options]").map(|i| i + 1).unwrap_or(lines.len());
        lines.insert(idx, format!("{key} = {value}\n"));
    }
    std::fs::write(&p, lines.concat().replace('\n', "\r\n"))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn organize_fit() {
        assert!(fits_organize(&ResourceCfg::default_cfg(), "00_Overrides"));
        // 게임 기본 Resource.cfg 처럼 오버레이 규칙이 없으면 맞지 않는다.
        let game = ResourceCfg::parse("Priority 500\nPackedFile *.package\nPackedFile *\\*.package\nPackedFile *\\*\\*.package\nPackedFile *\\*\\*\\*.package\nPackedFile *\\*\\*\\*\\*.package\n");
        assert!(!fits_organize(&game, "00_Overrides"));
        // 1단계만 읽는 옛 설정도 맞지 않는다.
        let shallow = ResourceCfg::parse("Priority 1000\nPackedFile 00_Overrides\\*.package\nPackedFile 00_Overrides\\*\\*.package\n\nPriority 500\nPackedFile *.package\nPackedFile *\\*.package\n");
        assert!(!fits_organize(&shallow, "00_Overrides"));

        let dir = std::env::temp_dir().join(format!("s4ccm_rc_test_{}", std::process::id()));
        let mods = dir.join("Mods");
        std::fs::create_dir_all(&mods).unwrap();
        let mods = mods.to_string_lossy().to_string();
        std::fs::write(cfg_path(&mods), "Priority 500\nPackedFile *.package\nDirectoryFiles Tray autoupdate\n").unwrap();
        assert!(needs_organize_change(&mods, "00_Overrides").unwrap());
        let backup = ensure_for_organize(&mods, "00_Overrides").unwrap();
        assert!(matches!(backup, Some(Some(_))));
        let (after, _) = load(&mods).unwrap();
        assert_eq!(after.rules, ResourceCfg::default_cfg().rules);
        assert_eq!(after.extra, vec![(500, "DirectoryFiles Tray autoupdate".to_string())]);
        assert!(!needs_organize_change(&mods, "00_Overrides").unwrap());
        assert_eq!(ensure_for_organize(&mods, "00_Overrides").unwrap(), None);   // 이미 맞으면 그대로
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn roundtrip() {
        let text = "Priority 1000\nPackedFile 00_Overrides\\*.package\nPackedFile 00_Overrides\\*\\*.package\n\nPriority 500\nPackedFile *.package\nPackedFile */*.package\nDirectoryFiles x\n";
        let cfg = ResourceCfg::parse(text);
        assert_eq!(
            cfg.rules,
            vec![
                Rule { priority: 1000, folder: "00_Overrides".into(), depth: 1 },
                Rule { priority: 500, folder: "".into(), depth: 1 }
            ]
        );
        assert_eq!(cfg.extra, vec![(500, "DirectoryFiles x".to_string())]);
        assert_eq!(
            cfg.render(),
            "Priority 1000\nPackedFile 00_Overrides\\*.package\nPackedFile 00_Overrides\\*\\*.package\n\nPriority 500\nPackedFile *.package\nPackedFile *\\*.package\nDirectoryFiles x\n"
        );
    }
}
