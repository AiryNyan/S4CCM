//! 사용자 설정(`%APPDATA%/S4CCM/config.json`).

use indexmap::IndexMap;
use serde_json::{json, Map, Value};

use crate::error::Result;
use crate::pyos;

pub const APP_NAME: &str = "S4CCM";
pub const VERSION: &str = "1.5.4";

pub fn app_dir() -> String {
    let base = match std::env::var("S4CCM_HOME").ok().filter(|s| !s.is_empty()) {
        Some(h) => h,
        None => {
            let appdata = std::env::var("APPDATA").unwrap_or_else(|_| std::env::var("USERPROFILE").unwrap_or_default());
            pyos::join(&appdata, APP_NAME)
        }
    };
    let _ = pyos::makedirs(&base);
    base
}

pub fn thumbs_dir() -> String {
    let d = pyos::join(&app_dir(), "thumbs");
    let _ = pyos::makedirs(&d);
    d
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub sims_dir: String,
    pub game_exe: String,
    pub clear_thumbcache_on_launch: bool,
    pub theme: String,
    pub view_mode: String,
    /// 업데이트 창에서 [이 버전 건너뛰기]를 누른 버전 (예: "v1.4.0"). Python 판에는 없는 값.
    pub skip_version: String,
    pub thumb_size: i64,
    pub folder_overrides: IndexMap<String, String>,
    /// 자동 정리가 건드리지 않는 폴더 (Mods 기준 상대 경로, `/` 구분). 사용자가 직접 관리하는 폴더. Python 판에는 없는 값.
    pub organize_exclude: Vec<String>,
    /// 자동 정리 제외 폴더를 라이브러리에 폴더 이름 항목으로 따로 보여 줄지. Python 판에는 없는 값.
    pub separate_excluded: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            sims_dir: String::new(),
            game_exe: String::new(),
            clear_thumbcache_on_launch: false,
            theme: "system".into(),
            view_mode: "grid".into(),
            skip_version: String::new(),
            thumb_size: 128,
            folder_overrides: IndexMap::new(),
            organize_exclude: Vec::new(),
            separate_excluded: false,
        }
    }
}

impl Config {
    pub fn mods_dir(&self) -> String {
        if self.sims_dir.is_empty() {
            String::new()
        } else {
            pyos::join(&self.sims_dir, "Mods")
        }
    }

    pub fn path() -> String {
        pyos::join(&app_dir(), "config.json")
    }

    pub fn load() -> Config {
        Self::load_from(&Self::path())
    }

    pub fn load_from(path: &str) -> Config {
        let mut c = Config::default();
        let Ok(bytes) = std::fs::read(path) else { return c };
        let Ok(Value::Object(data)) = serde_json::from_slice::<Value>(&bytes) else { return c };
        let s = |k: &str, dst: &mut String| {
            if let Some(v) = data.get(k).and_then(|v| v.as_str()) {
                *dst = v.to_string();
            }
        };
        s("sims_dir", &mut c.sims_dir);
        s("game_exe", &mut c.game_exe);
        s("theme", &mut c.theme);
        s("view_mode", &mut c.view_mode);
        s("skip_version", &mut c.skip_version);
        if let Some(v) = data.get("clear_thumbcache_on_launch").and_then(|v| v.as_bool()) {
            c.clear_thumbcache_on_launch = v;
        }
        if let Some(v) = data.get("separate_excluded").and_then(|v| v.as_bool()) {
            c.separate_excluded = v;
        }
        if let Some(v) = data.get("thumb_size").and_then(|v| v.as_i64()) {
            c.thumb_size = v;
        }
        if let Some(Value::Object(m)) = data.get("folder_overrides") {
            c.folder_overrides =
                m.iter().filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string()))).collect();
        }
        if let Some(Value::Array(a)) = data.get("organize_exclude") {
            c.set_organize_exclude(a.iter().filter_map(|v| v.as_str()));
        }
        c
    }

    /// 제외 폴더 목록을 정리해 넣는다: `\` → `/`, 앞뒤 `/` 제거, 빈 값·중복(대소문자 무시) 제거.
    pub fn set_organize_exclude<'a>(&mut self, folders: impl IntoIterator<Item = &'a str>) {
        let mut out: Vec<String> = Vec::new();
        for f in folders {
            let f = f.replace('\\', "/").trim().trim_matches('/').to_string();
            if !f.is_empty() && !out.iter().any(|o| o.eq_ignore_ascii_case(&f)) {
                out.push(f);
            }
        }
        self.organize_exclude = out;
    }

    /// `Mods/...` 상대 경로가 제외 폴더 안에 있는지.
    pub fn organize_excluded(&self, rel_path: &str) -> bool {
        let rel = rel_path.replace('\\', "/").to_lowercase();
        let Some(inner) = rel.strip_prefix("mods/") else { return false };
        self.organize_exclude.iter().any(|f| {
            let f = f.to_lowercase();
            inner == f || inner.starts_with(&format!("{f}/"))
        })
    }

    pub fn to_json(&self) -> Value {
        let overrides: Map<String, Value> =
            self.folder_overrides.iter().map(|(k, v)| (k.clone(), Value::String(v.clone()))).collect();
        json!({
            "sims_dir": self.sims_dir,
            "game_exe": self.game_exe,
            "clear_thumbcache_on_launch": self.clear_thumbcache_on_launch,
            "theme": self.theme,
            "view_mode": self.view_mode,
            "skip_version": self.skip_version,
            "thumb_size": self.thumb_size,
            "folder_overrides": overrides,
            "organize_exclude": self.organize_exclude,
            "separate_excluded": self.separate_excluded,
        })
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&Self::path())
    }

    pub fn save_to(&self, path: &str) -> Result<()> {
        let tmp = format!("{path}.tmp");
        // Python 판이 텍스트 모드로 쓰던 것과 같게 CRLF 로 저장한다.
        std::fs::write(&tmp, serde_json::to_string_pretty(&self.to_json())?.replace('\n', "\r\n"))?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn organize_exclude() {
        let mut c = Config::default();
        c.set_organize_exclude([r"\[수동모드]\", "", "[수동모드]", "Mine/Sub"]);
        assert_eq!(c.organize_exclude, vec!["[수동모드]".to_string(), "Mine/Sub".to_string()]);
        assert!(c.organize_excluded("Mods/[수동모드]/a.package"));
        assert!(c.organize_excluded("Mods/[수동모드]/deep/a.package"));
        assert!(c.organize_excluded("Mods/[수동모드]"));
        assert!(c.organize_excluded("Mods/mine/sub/a.package"));
        assert!(!c.organize_excluded("Mods/Mine/a.package"));
        assert!(!c.organize_excluded("Mods/[수동모드]2/a.package"));
        assert!(!c.organize_excluded("S4CCM_Disabled/[수동모드]/a.package"));
    }
}
