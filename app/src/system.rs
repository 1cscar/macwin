//! Windows integration: elevation, start-at-login, updates from GitHub Releases.

use serde::Serialize;
use std::os::windows::process::CommandExt;
use std::process::Command;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Registry::{RegDeleteKeyValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const TASK_NAME: &str = "MacWin";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// "owner/repo" baked in at build time (GitHub Actions sets GITHUB_REPOSITORY).
pub const UPDATE_REPO: Option<&str> = match option_env!("MACWIN_UPDATE_REPO") {
    Some(r) => Some(r),
    None => option_env!("GITHUB_REPOSITORY"),
};

pub fn is_elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut el = TOKEN_ELEVATION::default();
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut el as *mut _ as *mut _),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && el.TokenIsElevated != 0
    }
}

/// Start an elevated copy of ourselves (UAC prompt). Returns false if declined/failed.
pub fn relaunch_elevated(args: &str) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    unsafe {
        let r = ShellExecuteW(
            None,
            w!("runas"),
            &HSTRING::from(exe.as_os_str()),
            &HSTRING::from(args),
            None,
            SW_SHOWNORMAL,
        );
        r.0 as isize > 32
    }
}

fn run_quiet(program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn set_run_key(cmd: Option<&str>) -> Result<(), String> {
    unsafe {
        match cmd {
            Some(c) => {
                let data: Vec<u16> = c.encode_utf16().chain(Some(0)).collect();
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    RUN_KEY,
                    w!("MacWin"),
                    REG_SZ.0,
                    Some(data.as_ptr() as *const _),
                    (data.len() * 2) as u32,
                )
                .ok()
                .map_err(|e| e.to_string())
            }
            None => {
                let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, w!("MacWin"));
                Ok(())
            }
        }
    }
}

/// Register / unregister start-at-login.
/// Admin mode uses a Task Scheduler task with highest privileges (no UAC prompt
/// at every login); otherwise the per-user Run key.
pub fn apply_autostart(enabled: bool, admin: bool) -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let cmd = format!("\"{}\" --autostart", exe.display());
    let elevated = is_elevated();
    if !enabled {
        set_run_key(None)?;
        if elevated {
            run_quiet("schtasks", &["/Delete", "/TN", TASK_NAME, "/F"]);
        }
        return Ok("已取消開機自動啟動".into());
    }
    if admin && elevated {
        let ok = run_quiet("schtasks", &["/Create", "/TN", TASK_NAME, "/TR", &cmd, "/SC", "ONLOGON", "/RL", "HIGHEST", "/F"]);
        if ok {
            set_run_key(None)?;
            return Ok("已設定開機以系統管理員身分自動啟動".into());
        }
    } else if elevated {
        run_quiet("schtasks", &["/Delete", "/TN", TASK_NAME, "/F"]);
    }
    set_run_key(Some(&cmd))?;
    Ok(if admin { "已設定開機自動啟動（每次登入會詢問 UAC）".into() } else { "已設定開機自動啟動".into() })
}

/// Wait (up to 5 s) for a previous MacWin process to exit, e.g. after an elevated relaunch.
pub fn wait_for_pid(pid: u32) {
    use windows::Win32::Foundation::WAIT_EVENT;
    use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            let _: WAIT_EVENT = WaitForSingleObject(h, 5000);
            let _ = CloseHandle(h);
        }
    }
}

#[derive(Clone, Serialize)]
pub struct UpdateInfo {
    pub current: String,
    pub version: String,
    pub notes: Option<String>,
}

fn endpoint() -> Option<String> {
    UPDATE_REPO.map(|r| format!("https://github.com/{r}/releases/latest/download/latest.json"))
}

pub async fn check_update(app: &tauri::AppHandle) -> Result<Option<(tauri_plugin_updater::Update, UpdateInfo)>, String> {
    use tauri_plugin_updater::UpdaterExt;
    let url = endpoint().ok_or("這是本機開發版，沒有設定更新來源")?;
    let updater = app
        .updater_builder()
        .endpoints(vec![tauri::Url::parse(&url).map_err(|e| e.to_string())?])
        .map_err(|e| e.to_string())?
        .build()
        .map_err(|e| e.to_string())?;
    let update = updater.check().await.map_err(|e| e.to_string())?;
    Ok(update.map(|u| {
        let info = UpdateInfo { current: u.current_version.clone(), version: u.version.clone(), notes: u.body.clone() };
        (u, info)
    }))
}
