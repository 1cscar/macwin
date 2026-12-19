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

/// Full path of a shell item; `None` for "This PC" and the like.
unsafe fn item_path(item: &windows::Win32::UI::Shell::IShellItem) -> Option<String> {
    let name = item.GetDisplayName(windows::Win32::UI::Shell::SIGDN_FILESYSPATH).ok()?;
    let path = name.to_string().ok();
    windows::Win32::System::Com::CoTaskMemFree(Some(name.0 as *const _));
    path
}

/// The dialog turns the Desktop folder into the shell's virtual root, which it then
/// refuses to select. Filling in the folder's path while it is open makes it work.
mod desktop_fix {
    use windows::core::{implement, Result, HSTRING};
    use windows::Win32::UI::Shell::{
        IFileDialog, IFileDialogEvents, IFileDialogEvents_Impl, IShellItem, FDE_OVERWRITE_RESPONSE, FDE_SHAREVIOLATION_RESPONSE,
    };

    #[implement(IFileDialogEvents)]
    pub struct DesktopFix {
        pub desktop: Option<String>,
    }

    impl IFileDialogEvents_Impl for DesktopFix_Impl {
        fn OnFileOk(&self, _: Option<&IFileDialog>) -> Result<()> {
            Ok(())
        }
        fn OnFolderChanging(&self, _: Option<&IFileDialog>, _: Option<&IShellItem>) -> Result<()> {
            Ok(())
        }
        fn OnFolderChange(&self, dialog: Option<&IFileDialog>) -> Result<()> {
            let Some(dialog) = dialog else { return Ok(()) };
            unsafe {
                let here = dialog.GetFolder().ok().and_then(|f| super::item_path(&f));
                let name = if here.is_some() && here == self.desktop { here.unwrap_or_default() } else { String::new() };
                dialog.SetFileName(&HSTRING::from(name))
            }
        }
        fn OnSelectionChange(&self, _: Option<&IFileDialog>) -> Result<()> {
            Ok(())
        }
        fn OnShareViolation(&self, _: Option<&IFileDialog>, _: Option<&IShellItem>) -> Result<FDE_SHAREVIOLATION_RESPONSE> {
            Ok(FDE_SHAREVIOLATION_RESPONSE(0))
        }
        fn OnTypeChange(&self, _: Option<&IFileDialog>) -> Result<()> {
            Ok(())
        }
        fn OnOverwrite(&self, _: Option<&IFileDialog>, _: Option<&IShellItem>) -> Result<FDE_OVERWRITE_RESPONSE> {
            Ok(FDE_OVERWRITE_RESPONSE(0))
        }
    }
}

/// Explorer's "Select folder" dialog, starting at `current`.
pub fn pick_folder(owner: isize, current: &str) -> Result<Option<String>, String> {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{
        FOLDERID_Desktop, FileOpenDialog, IFileDialogEvents, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName, SHGetKnownFolderItem,
        FOS_PICKFOLDERS, KF_FLAG_DEFAULT,
    };
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let pick = || -> windows::core::Result<Option<String>> {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetOptions(dialog.GetOptions()? | FOS_PICKFOLDERS)?;
            dialog.SetTitle(&HSTRING::from("選擇存檔位置"))?;
            let desktop = SHGetKnownFolderItem::<_, IShellItem>(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None);
            let desktop_path = desktop.as_ref().ok().and_then(|d| item_path(d));
            let events: IFileDialogEvents = desktop_fix::DesktopFix { desktop: desktop_path.clone() }.into();
            dialog.Advise(&events)?;
            let from_desktop = current.is_empty() || current.eq_ignore_ascii_case("desktop");
            let start: windows::core::Result<IShellItem> =
                if from_desktop { desktop } else { SHCreateItemFromParsingName(&HSTRING::from(current), None) };
            if let Ok(item) = start {
                let _ = dialog.SetFolder(&item);
            }
            if let Err(e) = dialog.Show(HWND(owner as *mut _)) {
                return if e.code() == ERROR_CANCELLED.to_hresult() { Ok(None) } else { Err(e) };
            }
            let Some(path) = item_path(&dialog.GetResult()?) else { return Ok(Some(String::new())) };
            Ok(Some(if Some(&path) == desktop_path.as_ref() { "Desktop".into() } else { path }))
        };
        let result = match pick() {
            Ok(Some(p)) if p.is_empty() => Err("這個位置無法存檔，請選擇資料夾".into()),
            r => r.map_err(|e| e.to_string()),
        };
        if com {
            CoUninitialize();
        }
        result
    }
}

/// Windows 11 rounds framed windows only; ask for it on our frameless one.
pub fn round_corners(hwnd: isize) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
    unsafe {
        let _ = DwmSetWindowAttribute(
            HWND(hwnd as *mut _),
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &DWMWCP_ROUND as *const _ as *const _,
            std::mem::size_of_val(&DWMWCP_ROUND) as u32,
        );
    }
}
