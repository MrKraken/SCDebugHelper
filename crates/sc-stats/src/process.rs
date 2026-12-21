//! Detects the running game and its channel (LIVE, PTU, ...) from the executable's path.

use crate::tracker::GameProcess;

/// `...\StarCitizen\LIVE\Bin64\StarCitizen.exe` gives `LIVE`.
pub fn channel_from_exe_path(path: &str) -> Option<String> {
    let parts: Vec<&str> = path.split(['\\', '/']).filter(|p| !p.is_empty()).collect();
    let bin = parts.iter().rposition(|p| p.eq_ignore_ascii_case("bin64"))?;
    let channel = parts.get(bin.checked_sub(1)?)?;
    (!channel.contains(':')).then(|| channel.to_ascii_uppercase())
}

/// What `build_manifest.id` says about the installed build.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BuildInfo {
    pub branch: Option<String>,
    pub p4_change: Option<String>,
}

/// `...\PTU\Bin64\StarCitizen.exe` gives `...\PTU\build_manifest.id`.
pub fn manifest_path_from_exe_path(path: &str) -> Option<std::path::PathBuf> {
    let lower = path.to_ascii_lowercase();
    let at = lower.rfind("\\bin64").or_else(|| lower.rfind("/bin64"))?;
    if at == 0 {
        return None;
    }
    Some(std::path::PathBuf::from(&path[..at]).join("build_manifest.id"))
}

/// Parses the manifest JSON: `{"Data": {"Branch": "...", "RequestedP4ChangeNum": "..."}}`. Blank values are `None`.
pub fn parse_build_manifest(json: &str) -> BuildInfo {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else { return BuildInfo::default() };
    let text = |key: &str| {
        let s = match &value["Data"][key] {
            serde_json::Value::String(s) => s.trim().to_string(),
            serde_json::Value::Number(n) => n.to_string(),
            _ => String::new(),
        };
        (!s.is_empty()).then_some(s)
    };
    BuildInfo { branch: text("Branch"), p4_change: text("RequestedP4ChangeNum") }
}

/// Reads the manifest next to the game's `Bin64` folder; empty when it is missing or unreadable.
pub fn read_build_info(exe_path: &str) -> BuildInfo {
    manifest_path_from_exe_path(exe_path)
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|json| parse_build_manifest(&json))
        .unwrap_or_default()
}

/// The running game, or `None` when it isn't running (always `None` off Windows).
pub fn detect_game() -> Option<GameProcess> {
    #[cfg(windows)]
    {
        windows::detect()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(windows)]
mod windows {
    use super::{GameProcess, channel_from_exe_path, read_build_info};
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};

    const EXE: &str = "starcitizen.exe";

    fn exe_name(entry: &PROCESSENTRY32W) -> String {
        let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
        String::from_utf16_lossy(&entry.szExeFile[..len])
    }

    fn image_path(pid: u32) -> Option<String> {
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return None;
            }
            let mut buffer = vec![0u16; 1024];
            let mut size = buffer.len() as u32;
            let ok = QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut size);
            CloseHandle(handle);
            (ok != 0).then(|| String::from_utf16_lossy(&buffer[..size as usize]))
        }
    }

    pub fn detect() -> Option<GameProcess> {
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snapshot == INVALID_HANDLE_VALUE {
                return None;
            }
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            let mut found = None;
            let mut ok = Process32FirstW(snapshot, &mut entry);
            while ok != 0 {
                if exe_name(&entry).eq_ignore_ascii_case(EXE) {
                    found = Some(entry.th32ProcessID);
                    break;
                }
                ok = Process32NextW(snapshot, &mut entry);
            }
            CloseHandle(snapshot);
            found.map(|pid| {
                let path = image_path(pid);
                let build = path.as_deref().map(read_build_info).unwrap_or_default();
                GameProcess {
                    channel: path.as_deref().and_then(channel_from_exe_path),
                    branch: build.branch,
                    p4_change: build.p4_change,
                    game_log: path.as_deref().and_then(sc_gamelog::game_log_path_from_exe_path),
                }
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_comes_from_the_folder_above_bin64() {
        let live = r"C:\Program Files\Roberts Space Industries\StarCitizen\LIVE\Bin64\StarCitizen.exe";
        assert_eq!(channel_from_exe_path(live).as_deref(), Some("LIVE"));
        assert_eq!(channel_from_exe_path(r"F:\StarCitizen\ptu\bin64\StarCitizen.exe").as_deref(), Some("PTU"));
        assert_eq!(channel_from_exe_path("/games/StarCitizen/TECH-PREVIEW/Bin64/StarCitizen.exe").as_deref(), Some("TECH-PREVIEW"));
        assert_eq!(channel_from_exe_path(r"C:\Bin64\StarCitizen.exe"), None, "a drive is not a channel");
        assert_eq!(channel_from_exe_path(r"C:\Games\StarCitizen.exe"), None);
        assert_eq!(channel_from_exe_path(""), None);
    }

    #[test]
    fn manifest_sits_in_the_folder_above_bin64() {
        let p = manifest_path_from_exe_path(r"F:\StarCitizen\PTU\Bin64\StarCitizen.exe").unwrap();
        assert_eq!(p, std::path::PathBuf::from(r"F:\StarCitizen\PTU").join("build_manifest.id"));
        let p = manifest_path_from_exe_path("/games/StarCitizen/LIVE/bin64/StarCitizen.exe").unwrap();
        assert_eq!(p, std::path::PathBuf::from("/games/StarCitizen/LIVE").join("build_manifest.id"));
        assert_eq!(manifest_path_from_exe_path(r"C:\Games\StarCitizen.exe"), None);
    }

    #[test]
    fn parses_branch_and_p4_change() {
        let json = r#"{ "Data": { "Branch": "sc-alpha-5.0.0", "RequestedP4ChangeNum": "13416434", "Tag": "public" } }"#;
        let info = parse_build_manifest(json);
        assert_eq!(info.branch.as_deref(), Some("sc-alpha-5.0.0"));
        assert_eq!(info.p4_change.as_deref(), Some("13416434"));
        let numeric = parse_build_manifest(r#"{ "Data": { "Branch": " ", "RequestedP4ChangeNum": 42 } }"#);
        assert_eq!((numeric.branch, numeric.p4_change.as_deref()), (None, Some("42")));
        assert_eq!(parse_build_manifest("not json"), BuildInfo::default());
        assert_eq!(parse_build_manifest("{}"), BuildInfo::default());
    }

    #[test]
    fn reads_the_manifest_from_disk() {
        let dir = std::env::temp_dir().join(format!("sc-stats-manifest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Bin64")).unwrap();
        let exe = dir.join("Bin64").join("StarCitizen.exe").to_string_lossy().to_string();
        assert_eq!(read_build_info(&exe), BuildInfo::default(), "a missing manifest is not an error");
        std::fs::write(dir.join("build_manifest.id"), r#"{"Data":{"Branch":"b","RequestedP4ChangeNum":"7"}}"#).unwrap();
        assert_eq!(read_build_info(&exe), BuildInfo { branch: Some("b".into()), p4_change: Some("7".into()) });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn detection_never_panics() {
        let _ = detect_game();
    }
}
