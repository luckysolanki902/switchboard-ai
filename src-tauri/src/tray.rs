use super::{
    detect_native_app, launch_existing_app, original_icon_rgba, render_icon_rgba, set_hidden,
    Profile, Provider,
};
use crate::store::{load_profiles, read_app_labels, store_task, AppLabels};
use muda::{
    CheckMenuItem, ContextMenu, Icon, IconMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu,
};
use objc2::{msg_send, runtime::NSObjectProtocol, sel};
use objc2_app_kit::NSMenu;
use std::{collections::BTreeMap, error::Error};
use tauri::{
    image::Image,
    tray::{TrayIcon, TrayIconBuilder},
    AppHandle, Emitter, Manager,
};
use tauri_plugin_autostart::ManagerExt;
use uuid::Uuid;

pub(super) const TRAY: &str = "profiles";
// Verify and decode each installed editor once per refresh, off the AppKit thread.
type Installed = BTreeMap<Provider, Option<Vec<u8>>>;

#[derive(Default)]
struct MenuRefresh(tauri::async_runtime::Mutex<()>);

#[derive(Default)]
struct LoginUpdate(tauri::async_runtime::Mutex<()>);

pub(super) fn setup(app: &AppHandle, start_hidden: bool) -> Result<(), Box<dyn Error>> {
    app.manage(MenuRefresh::default());
    app.manage(LoginUpdate::default());
    let tray = TrayIconBuilder::with_id(TRAY)
        .icon_templated(tray_mark())
        .tooltip("Switchboard AI")
        .on_menu_event(|app, event| handle_event(app, event.id().as_ref()))
        .build(app)?;
    install_menu(
        &tray,
        Vec::new(),
        AppLabels::new(),
        Installed::new(),
        None,
        None,
    )?;
    // macOS builds start with an invisible workspace, including login and
    // profile-shortcut launches. Show it only after the menu is ready.
    if !start_hidden {
        show_workspace(app);
    }
    refresh(app);
    Ok(())
}

fn tray_mark() -> Image<'static> {
    let mut rgba = vec![0; 18 * 18 * 4];
    for (offset_x, offset_y, alpha) in [(2, 2, 255), (10, 2, 140), (2, 10, 140), (10, 10, 255)] {
        for y in 0..6 {
            for x in 0..6 {
                if (x == 0 || x == 5) && (y == 0 || y == 5) {
                    continue;
                }
                let index = ((offset_y + y) * 18 + offset_x + x) * 4;
                rgba[index + 3] = alpha;
            }
        }
    }
    Image::new_owned(rgba, 18, 18)
}

pub(super) fn refresh(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(error) = refresh_menu(&app).await {
            eprintln!("Could not refresh profile menu: {error}");
        }
    });
}

async fn refresh_menu(app: &AppHandle) -> Result<(), String> {
    let Some(tray) = app.tray_by_id(TRAY) else {
        return Ok(());
    };
    let state = app.state::<MenuRefresh>();
    let _refresh = state.0.lock().await;
    let profiles = load_profiles(app.clone()).await?;
    let labels = store_task(app.clone(), read_app_labels).await?;
    let handle = app.clone();
    let (installed, login) = tauri::async_runtime::spawn_blocking(move || {
        let installed = Provider::ALL
            .into_iter()
            .filter_map(|provider| {
                let executable = detect_native_app(provider).ok()?;
                Some((provider, original_icon_rgba(provider, &executable, 16)))
            })
            .collect::<Installed>();
        (installed, login_enabled(handle).ok())
    })
    .await
    .map_err(|error| error.to_string())?;
    let theme = app.get_webview_window("main").and_then(|w| w.theme().ok());
    install_menu(&tray, profiles, labels, installed, login, theme)
}

fn install_menu(
    tray: &TrayIcon,
    profiles: Vec<Profile>,
    labels: AppLabels,
    installed: Installed,
    login: Option<bool>,
    theme: Option<tauri::Theme>,
) -> Result<(), String> {
    tray.with_inner_tray_icon(move |native| {
        let menu = build_menu(&profiles, &labels, &installed, login, theme)
            .map_err(|error| error.to_string())?;
        // SAFETY: Muda owns this NSMenu for the lifetime of menu. Tauri runs this callback
        // on the main thread and tray-icon will present the same NSMenu.
        let appkit_menu = unsafe { menu.ns_menu().cast::<NSMenu>().as_ref() }
            .ok_or("Could not access the AppKit profile menu")?;
        for item in appkit_menu.itemArray().iter() {
            if item.image().is_some() && item.respondsToSelector(sel!(setPreferredImageVisibility:))
            {
                // SAFETY: AppKit exposes this NSInteger setter on macOS 27.
                // NSMenuItemImageVisibilityVisible has the value 1.
                let _: () = unsafe { msg_send![&*item, setPreferredImageVisibility: 1isize] };
            }
        }
        native.set_menu(Some(Box::new(menu)));
        Ok(())
    })
    .map_err(|error| error.to_string())?
}

fn build_menu(
    profiles: &[Profile],
    labels: &AppLabels,
    installed: &Installed,
    login: Option<bool>,
    theme: Option<tauri::Theme>,
) -> Result<Menu, Box<dyn Error>> {
    let menu = Menu::new();
    let visibility = Submenu::new("Show or Hide Profiles", true);
    for provider in Provider::ALL {
        let visible = profiles
            .iter()
            .filter(|p| p.provider == provider && !p.archived && !p.hidden);
        let group = profiles
            .iter()
            .filter(|p| p.provider == provider && !p.archived);
        let existing = installed.contains_key(&provider);
        let original = installed.get(&provider).and_then(Option::as_deref);
        if existing || visible.clone().next().is_some() {
            menu.append(&MenuItem::new(provider.display_name(), false, None))?;
            if existing {
                let label = labels.get(&provider);
                let name = label.map_or("Main", |item| item.name.as_str());
                let color = label.map_or("original", |item| item.color.as_str());
                append_profile(
                    &menu,
                    format!("main:{}", provider.key()),
                    name,
                    color,
                    provider,
                    original,
                    theme,
                )?;
            }
            for profile in visible {
                append_profile(
                    &menu,
                    format!("open:{}", profile.id),
                    &profile.name,
                    &profile.color,
                    provider,
                    original,
                    theme,
                )?;
            }
            menu.append(&PredefinedMenuItem::separator())?;
        }
        if group.clone().next().is_some() {
            let section = Submenu::new(provider.display_name(), true);
            for profile in group {
                let action = if profile.hidden { "show" } else { "hide" };
                section.append(&CheckMenuItem::with_id(
                    format!("{action}:{}", profile.id),
                    &profile.name,
                    true,
                    !profile.hidden,
                    None,
                ))?;
            }
            visibility.append(&section)?;
        }
    }
    if profiles.iter().any(|p| !p.archived) {
        menu.append(&visibility)?;
        menu.append(&PredefinedMenuItem::separator())?;
    }
    menu.append(&MenuItem::with_id(
        "workspace",
        "Open Switchboard",
        true,
        None,
    ))?;
    menu.append(&CheckMenuItem::with_id(
        "login",
        "Open at Login",
        login.is_some(),
        login.unwrap_or(false),
        None,
    ))?;
    menu.append(&MenuItem::with_id("quit", "Quit Switchboard", true, None))?;
    Ok(menu)
}

fn append_profile(
    menu: &Menu,
    id: String,
    name: &str,
    color: &str,
    provider: Provider,
    original: Option<&[u8]>,
    theme: Option<tauri::Theme>,
) -> Result<(), Box<dyn Error>> {
    let profile = Profile {
        id: Uuid::nil(),
        name: name.to_owned(),
        provider,
        color: color.to_owned(),
        hidden: false,
        archived: false,
    };
    let rgba = original
        .filter(|_| color == "original")
        .map(|bytes| bytes.to_vec())
        .unwrap_or_else(|| render_icon_rgba(&profile, 16, theme));
    let icon = Icon::from_rgba(rgba, 16, 16)?;
    menu.append(&IconMenuItem::with_id(id, name, true, Some(icon), None))?;
    Ok(())
}

pub(super) fn show_workspace(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn handle_event(app: &AppHandle, id: &str) {
    match id {
        "quit" => app.exit(0),
        "workspace" => show_workspace(app),
        _ => {
            let app = app.clone();
            let id = id.to_owned();
            tauri::async_runtime::spawn(async move {
                if let Err(error) = run_action(&app, &id).await {
                    show_workspace(&app);
                    let _ = app.emit("menu-error", error);
                }
            });
        }
    }
}

async fn run_action(app: &AppHandle, id: &str) -> Result<(), String> {
    if id == "login" {
        change_login(app, None).await?;
        return Ok(());
    }
    let Some((action, target)) = id.split_once(':') else {
        return Ok(());
    };
    if action == "main" {
        let provider = Provider::ALL
            .into_iter()
            .find(|p| p.key() == target)
            .ok_or("Unknown desktop app")?;
        return launch_existing_app(app.clone(), provider).await;
    }
    let profile = Uuid::parse_str(target).map_err(|_| "Invalid profile")?;
    match action {
        "open" => super::launch_profile(app.clone(), profile).await,
        "hide" | "show" => {
            set_hidden(app.clone(), profile, action == "hide").await?;
            app.emit("menu-profiles", ())
                .map_err(|error| error.to_string())
        }
        _ => Ok(()),
    }
}

#[tauri::command]
pub(super) fn login_enabled(app: AppHandle) -> Result<bool, String> {
    app.autolaunch()
        .is_enabled()
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub(super) async fn set_login_enabled(app: AppHandle, enabled: bool) -> Result<bool, String> {
    change_login(&app, Some(enabled)).await
}

async fn change_login(app: &AppHandle, requested: Option<bool>) -> Result<bool, String> {
    let state = app.state::<LoginUpdate>();
    let _update = state.0.lock().await;
    let handle = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let login = handle.autolaunch();
        let current = login.is_enabled().map_err(|error| error.to_string())?;
        let enabled = requested.unwrap_or(!current);
        if enabled != current {
            let result = if enabled {
                login.enable()
            } else {
                login.disable()
            };
            result.map_err(|error| error.to_string())?;
        }
        login.is_enabled().map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?;
    if let Ok(enabled) = result {
        let _ = app.emit("login-preference", enabled);
    }
    refresh(app);
    result
}
