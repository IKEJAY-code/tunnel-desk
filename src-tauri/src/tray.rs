use crate::models::AppLanguage;
use tauri::{
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    App, AppHandle, Emitter, Manager, Runtime, Wry,
};
use tauri_plugin_autostart::ManagerExt;

pub struct TrayState {
    show: MenuItem<Wry>,
    connect_all: MenuItem<Wry>,
    disconnect_all: MenuItem<Wry>,
    running: MenuItem<Wry>,
    abnormal: MenuItem<Wry>,
    autostart: MenuItem<Wry>,
    quit: MenuItem<Wry>,
    language: std::sync::Mutex<AppLanguage>,
}

impl TrayState {
    pub fn update_counts(&self, running: usize, abnormal: usize) {
        let language = self
            .language
            .lock()
            .map(|value| value.clone())
            .unwrap_or(AppLanguage::ZhCn);
        let (running_label, abnormal_label) = match language {
            AppLanguage::ZhCn => ("当前运行", "当前异常"),
            AppLanguage::En => ("Running", "Issues"),
        };
        let _ = self.running.set_text(format!("{running_label}: {running}"));
        let _ = self
            .abnormal
            .set_text(format!("{abnormal_label}: {abnormal}"));
    }

    pub fn set_language(&self, language: AppLanguage) {
        if let Ok(mut current) = self.language.lock() {
            *current = language.clone();
        }
        let labels = labels(&language);
        let _ = self.show.set_text(labels.show);
        let _ = self.connect_all.set_text(labels.connect_all);
        let _ = self.disconnect_all.set_text(labels.disconnect_all);
        let _ = self.autostart.set_text(labels.autostart);
        let _ = self.quit.set_text(labels.quit);
    }
}

struct Labels {
    show: &'static str,
    connect_all: &'static str,
    disconnect_all: &'static str,
    running: &'static str,
    abnormal: &'static str,
    autostart: &'static str,
    quit: &'static str,
}

fn labels(language: &AppLanguage) -> Labels {
    match language {
        AppLanguage::ZhCn => Labels {
            show: "显示主窗口",
            connect_all: "全部连接",
            disconnect_all: "全部断开",
            running: "当前运行: 0",
            abnormal: "当前异常: 0",
            autostart: "切换开机启动",
            quit: "退出软件…",
        },
        AppLanguage::En => Labels {
            show: "Show Tunnel Desk",
            connect_all: "Connect all",
            disconnect_all: "Disconnect all",
            running: "Running: 0",
            abnormal: "Issues: 0",
            autostart: "Toggle launch at startup",
            quit: "Quit…",
        },
    }
}

pub fn build_tray(app: &mut App, language: AppLanguage) -> tauri::Result<()> {
    let text = labels(&language);
    let show = MenuItem::with_id(app, "show", text.show, true, None::<&str>)?;
    let connect_all = MenuItem::with_id(app, "connect_all", text.connect_all, true, None::<&str>)?;
    let disconnect_all = MenuItem::with_id(
        app,
        "disconnect_all",
        text.disconnect_all,
        true,
        None::<&str>,
    )?;
    let running = MenuItem::with_id(app, "running", text.running, false, None::<&str>)?;
    let abnormal = MenuItem::with_id(app, "abnormal", text.abnormal, false, None::<&str>)?;
    let autostart = MenuItem::with_id(app, "autostart", text.autostart, true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", text.quit, true, None::<&str>)?;
    let separator_one = PredefinedMenuItem::separator(app)?;
    let separator_two = PredefinedMenuItem::separator(app)?;
    let separator_three = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(
        app,
        &[
            &show,
            &separator_one,
            &connect_all,
            &disconnect_all,
            &separator_two,
            &running,
            &abnormal,
            &separator_three,
            &autostart,
            &quit,
        ],
    )?;

    let icon = app.default_window_icon().cloned();
    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip("Tunnel Desk")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(handle_menu_event)
        .on_tray_icon_event(|tray, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                show_main_window(tray.app_handle());
            }
        });
    if let Some(icon) = icon {
        builder = builder.icon(icon);
    }
    builder.build(app)?;
    app.manage(TrayState {
        show,
        connect_all,
        disconnect_all,
        running,
        abnormal,
        autostart,
        quit,
        language: std::sync::Mutex::new(language),
    });
    Ok(())
}

fn handle_menu_event(app: &AppHandle, event: tauri::menu::MenuEvent) {
    match event.id.as_ref() {
        "show" => show_main_window(app),
        "connect_all" => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let _ = crate::commands::start_all_internal(app).await;
            });
        }
        "disconnect_all" => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let state = app.state::<crate::AppState>();
                state.manager.stop_all(&app).await;
            });
        }
        "autostart" => {
            let manager = app.autolaunch();
            let enabled = manager.is_enabled().unwrap_or(false);
            let _ = if enabled {
                manager.disable()
            } else {
                manager.enable()
            };
            let app_for_config = app.clone();
            tauri::async_runtime::spawn(async move {
                let state = app_for_config.state::<crate::AppState>();
                let mut config = state.config.write().await;
                config.settings.launch_at_startup = !enabled;
                let _ = state.store.save(&config);
            });
            let _ = app.emit("app://autostart-changed", !enabled);
        }
        "quit" => {
            show_main_window(app);
            let _ = app.emit("app://confirm-quit", ());
        }
        _ => {}
    }
}

pub fn show_main_window<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}
