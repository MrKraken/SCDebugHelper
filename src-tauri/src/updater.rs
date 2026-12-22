//! Opt-in update check. It asks GitHub for the latest release and compares its tag with the running version.
//! Nothing is downloaded or installed: the user is pointed at the release page. The only request made is a plain
//! HTTPS GET to `api.github.com`, and only when the setting is on or the user presses "Check now".

use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_opener::OpenerExt;

use crate::settings::Settings;
use crate::state::AppState;

const REPO: &str = "MrKraken/SCDebugHelper";
const RELEASE_URL_PREFIX: &str = "https://github.com/MrKraken/SCDebugHelper/";
pub const EVENT: &str = "update:available";
const STARTUP_DELAY: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UpdateInfo {
    pub version: String,
    pub url: String,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
}

/// The newest known update, so late-opening windows and the tray can show it.
#[derive(Default)]
pub struct UpdateState(Mutex<Option<UpdateInfo>>);

impl UpdateState {
    pub fn get(&self) -> Option<UpdateInfo> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn set(&self, info: Option<UpdateInfo>) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = info;
    }
}

/// `Some` when `release` is newer than `current`. A tag or URL that doesn't look right is an error.
fn newer(current: &str, release: Release) -> Result<Option<UpdateInfo>, String> {
    let parse = |v: &str| semver::Version::parse(v.trim().trim_start_matches('v')).map_err(|e| format!("bad version '{v}': {e}"));
    let latest = parse(&release.tag_name)?;
    if !release.html_url.starts_with(RELEASE_URL_PREFIX) {
        return Err("unexpected release URL".into());
    }
    Ok((latest > parse(current)?).then(|| UpdateInfo { version: latest.to_string(), url: release.html_url }))
}

fn fetch(current: &str) -> Result<Option<UpdateInfo>, String> {
    let release: Release = ureq::get(&format!("https://api.github.com/repos/{REPO}/releases/latest"))
        .set("User-Agent", &format!("SCDebugHelper/{current}"))
        .set("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(10))
        .call()
        .map_err(|e| e.to_string())?
        .into_json()
        .map_err(|e| e.to_string())?;
    newer(current, release)
}

/// Runs one check, remembers the result and tells the windows and the tray.
pub async fn check(app: &AppHandle) -> Result<Option<UpdateInfo>, String> {
    let current = env!("CARGO_PKG_VERSION");
    let found = tauri::async_runtime::spawn_blocking(move || fetch(current)).await.map_err(|e| e.to_string())??;
    app.state::<UpdateState>().set(found.clone());
    let _ = app.emit(EVENT, &found);
    crate::tray::sync_update(app, found.as_ref());
    Ok(found)
}

/// At launch, checks once if the user opted in.
pub fn spawn_startup_check(app: &AppHandle, settings: &Settings) {
    if !settings.check_updates {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(STARTUP_DELAY).await;
        // Re-read the setting: the user may have switched it off during the delay.
        if !app.state::<AppState>().settings().check_updates {
            return;
        }
        if let Err(e) = check(&app).await {
            log::warn!("update check failed: {e}");
        }
    });
}

/// Opens the known release page in the default browser.
pub fn open_release_page(app: &AppHandle) -> Result<(), String> {
    let info = app.state::<UpdateState>().get().ok_or("no update is known")?;
    app.opener().open_url(info.url, None::<&str>).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, url: &str) -> Release {
        Release { tag_name: tag.into(), html_url: url.into() }
    }
    const URL: &str = "https://github.com/MrKraken/SCDebugHelper/releases/tag/v0.1.2";

    #[test]
    fn newer_release_is_reported() {
        let info = newer("0.1.1", release("v0.1.2", URL)).unwrap().unwrap();
        assert_eq!(info, UpdateInfo { version: "0.1.2".into(), url: URL.into() });
    }

    #[test]
    fn same_or_older_is_not() {
        assert_eq!(newer("0.1.2", release("v0.1.2", URL)).unwrap(), None);
        assert_eq!(newer("0.2.0", release("v0.1.2", URL)).unwrap(), None);
    }

    #[test]
    fn compares_numerically() {
        assert!(newer("0.9.0", release("v0.10.0", URL)).unwrap().is_some());
    }

    #[test]
    fn bad_tag_or_url_is_an_error() {
        assert!(newer("0.1.1", release("latest", URL)).is_err());
        assert!(newer("0.1.1", release("v0.1.2", "https://evil.example/x")).is_err());
    }
}
