//! The tray icon: a status dot (green live, amber waiting, red offline), and a menu for the common switches.

use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

use crate::settings::Settings;
use crate::state::{self, update_settings};
use crate::telemetry::{ConnState, Snapshot};

const ID: &str = "main-tray";

pub struct Tray {
    icon: TrayIcon,
    micro: CheckMenuItem<tauri::Wry>,
    pin: CheckMenuItem<tauri::Wry>,
    pin_micro: CheckMenuItem<tauri::Wry>,
    record: CheckMenuItem<tauri::Wry>,
    boot: CheckMenuItem<tauri::Wry>,
    update: MenuItem<tauri::Wry>,
}

const CHECK_LABEL: &str = "Check for updates";

/// A 32×32 filled circle.
fn dot(rgb: [u8; 3]) -> Image<'static> {
    const N: u32 = 32;
    let mut rgba = Vec::with_capacity((N * N * 4) as usize);
    let c = (N as f32 - 1.0) / 2.0;
    for y in 0..N {
        for x in 0..N {
            let d = ((x as f32 - c).powi(2) + (y as f32 - c).powi(2)).sqrt();
            let alpha = ((14.5 - d).clamp(0.0, 1.0) * 255.0) as u8;
            rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], alpha]);
        }
    }
    Image::new_owned(rgba, N, N)
}

fn colour(status: ConnState, has_debug: bool) -> ([u8; 3], &'static str) {
    match status {
        ConnState::Online if has_debug => ([0x3f, 0xb9, 0x50], "Live"),
        ConnState::Online => ([0xd2, 0x99, 0x22], "Connected, no debug data"),
        ConnState::Waiting | ConnState::Connecting => ([0xd2, 0x99, 0x22], "Waiting for the game"),
        ConnState::Offline => ([0xda, 0x36, 0x33], "Offline"),
    }
}

pub fn build(app: &AppHandle, s: &Settings) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Debug Helper", true, None::<&str>)?;
    let micro = CheckMenuItem::with_id(app, "micro", "Micro window", true, s.micro_open, None::<&str>)?;
    let pin = CheckMenuItem::with_id(app, "pin", "Pin main window on top", true, s.pinned, None::<&str>)?;
    let pin_micro = CheckMenuItem::with_id(app, "pin_micro", "Pin micro window on top", true, s.micro_pinned, None::<&str>)?;
    let record = CheckMenuItem::with_id(app, "record", "Record statistics", true, s.stats_enabled, None::<&str>)?;
    let boot = CheckMenuItem::with_id(app, "boot", "Start with Windows", true, s.run_at_boot, None::<&str>)?;
    let update = MenuItem::with_id(app, "update", CHECK_LABEL, true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &open,
            &PredefinedMenuItem::separator(app)?,
            &micro,
            &pin,
            &pin_micro,
            &record,
            &PredefinedMenuItem::separator(app)?,
            &boot,
            &update,
            &PredefinedMenuItem::separator(app)?,
            &quit,
        ],
    )?;
    let (rgb, text) = colour(ConnState::Offline, false);
    let icon = TrayIconBuilder::with_id(ID)
        .icon(dot(rgb))
        .tooltip(format!("SC Debug Helper: {text}"))
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => state::show_main(app),
            "micro" => update_settings(app, |s| s.micro_open = !s.micro_open),
            "pin" => update_settings(app, |s| s.pinned = !s.pinned),
            "pin_micro" => update_settings(app, |s| s.micro_pinned = !s.micro_pinned),
            "record" => update_settings(app, |s| s.stats_enabled = !s.stats_enabled),
            "boot" => update_settings(app, |s| s.run_at_boot = !s.run_at_boot),
            "update" => {
                let app = app.clone();
                if app.state::<crate::updater::UpdateState>().get().is_some() {
                    let _ = crate::updater::open_release_page(&app);
                } else {
                    // A manual check; the result arrives through the tray label and the update event.
                    tauri::async_runtime::spawn(async move {
                        if let Err(e) = crate::updater::check(&app).await {
                            log::warn!("update check failed: {e}");
                        }
                    });
                }
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                state::show_main(tray.app_handle());
            }
        })
        .build(app)?;
    app.manage(Tray { icon, micro, pin, pin_micro, record, boot, update });
    Ok(())
}

/// Shows the available version in the menu, or the plain label again when there is none.
pub fn sync_update(app: &AppHandle, info: Option<&crate::updater::UpdateInfo>) {
    let Some(tray) = app.try_state::<Tray>() else { return };
    let label = match info {
        Some(i) => format!("Update available: v{} (open page)", i.version),
        None => CHECK_LABEL.to_string(),
    };
    let _ = tray.update.set_text(label);
}

/// Updates the dot and tooltip for a new connection state.
pub fn refresh(app: &AppHandle, snapshot: &Snapshot) {
    let Some(tray) = app.try_state::<Tray>() else { return };
    let (rgb, text) = colour(snapshot.status, snapshot.debug.is_some());
    let _ = tray.icon.set_icon(Some(dot(rgb)));
    let tip = match snapshot.debug.as_ref().and_then(|d| d.fps) {
        Some(fps) if snapshot.status == ConnState::Online => format!("SC Debug Helper: {text} · {fps:.0} fps"),
        _ => format!("SC Debug Helper: {text}"),
    };
    let _ = tray.icon.set_tooltip(Some(tip));
}

/// Keeps the menu's check marks in step with the settings.
pub fn sync_menu(app: &AppHandle, s: &Settings) {
    let Some(tray) = app.try_state::<Tray>() else { return };
    let _ = tray.micro.set_checked(s.micro_open);
    let _ = tray.pin.set_checked(s.pinned);
    let _ = tray.pin_micro.set_checked(s.micro_pinned);
    let _ = tray.record.set_checked(s.stats_enabled);
    let _ = tray.boot.set_checked(s.run_at_boot);
}
