//! 게임 실행과 실행 여부 확인.

use std::process::Command;

use crate::error::Result;
use crate::pyos;

pub fn launch(exe: &str, sims_dir: &str, clear_thumbcache: bool) -> Result<()> {
    if clear_thumbcache {
        clear_thumbcache_file(sims_dir)?;
    }
    Command::new(exe).current_dir(pyos::dirname(exe)).spawn()?;
    Ok(())
}

/// 게임의 썸네일 캐시(`localthumbcache.package`)를 휴지통으로 보낸다. 지웠으면 true, 파일이 없었으면 false.
/// 게임은 다음 실행 때 이 파일을 새로 만든다.
pub fn clear_thumbcache_file(sims_dir: &str) -> Result<bool> {
    let cache = pyos::join(sims_dir, "localthumbcache.package");
    if !pyos::isfile(&cache) {
        return Ok(false);
    }
    trash::delete(&cache)?;
    Ok(true)
}

/// 심즈 4 실행 파일 이름 (DirectX 11 / DirectX 9).
pub const GAME_EXES: [&str; 2] = ["TS4_x64.exe", "TS4_DX9_x64.exe"];

/// 게임이 켜져 있으면 그 실행 파일 이름. 꺼져 있으면 None.
/// 검증용: 환경 변수 S4CCM_TEST_GAME_RUNNING 에 이름을 넣으면 켜져 있다고 본다.
pub fn running_game() -> Option<String> {
    if let Ok(fake) = std::env::var("S4CCM_TEST_GAME_RUNNING") {
        if !fake.is_empty() {
            return Some(fake);
        }
    }
    running_process(&GAME_EXES)
}

pub fn game_running() -> bool {
    running_game().is_some()
}

/// 게임이 켜져 있을 때 파일 작업을 막으며 보여 줄 문구.
pub fn game_running_message(exe: &str) -> String {
    format!(
        "게임이 실행 중입니다 ({exe}).
게임이 켜져 있는 동안에는 CC 파일을 옮기거나 지울 수 없습니다.
게임을 완전히 끈 뒤 다시 시도해 주세요."
    )
}

#[cfg(windows)]
fn running_process(names: &[&str]) -> Option<String> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = None;
        let mut ok = Process32FirstW(snap, &mut entry) != 0;
        while ok {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
            if let Some(n) = names.iter().find(|n| n.eq_ignore_ascii_case(&name)) {
                found = Some(n.to_string());
                break;
            }
            ok = Process32NextW(snap, &mut entry) != 0;
        }
        CloseHandle(snap);
        found
    }
}

#[cfg(not(windows))]
fn running_process(_names: &[&str]) -> Option<String> {
    None
}
