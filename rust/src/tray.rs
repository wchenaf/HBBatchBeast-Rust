use tauri::image::Image;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

fn show_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn menu_labels(lang: &str) -> (&'static str, &'static str) {
    if lang.trim().to_lowercase().starts_with("zh") {
        ("显示主窗口", "退出")
    } else {
        ("Show", "Quit")
    }
}

fn build_menu(app: &AppHandle, lang: &str) -> tauri::Result<Menu<tauri::Wry>> {
    let (show, quit) = menu_labels(lang);
    let show_item = MenuItem::with_id(app, "show", show, true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", quit, true, None::<&str>)?;
    Menu::with_items(app, &[&show_item, &quit_item])
}

pub fn build(app: &AppHandle, lang: &str) -> tauri::Result<()> {
    let menu = build_menu(app, lang)?;

    let mut builder = TrayIconBuilder::with_id("main-tray")
        .tooltip("HBBatchBeast")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_window(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_window(tray.app_handle());
            }
        });
    if let Ok(img) = Image::from_bytes(include_bytes!("../icons/icon.png")) {
        builder = builder.icon(img);
    }
    builder.build(app)?;
    Ok(())
}

/// Rebuild the tray menu labels after the UI language changes.
pub fn set_language(app: Option<&AppHandle>, lang: &str) {
    if let Some(a) = app {
        if let Ok(menu) = build_menu(a, lang) {
            if let Some(tray) = a.tray_by_id("main-tray") {
                let _ = tray.set_menu(Some(menu));
            }
        }
    }
}
