use super::{DesktopOption, Runtime};
use crate::error::{AppError, Result};
use tauri::{
    image::Image,
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu, WINDOW_SUBMENU_ID},
    AppHandle, Emitter, Manager, Wry,
};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_dialog::DialogExt;

pub(crate) fn app_menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    use PredefinedMenuItem as Item;
    let app_menu = Submenu::with_items(
        app,
        "米家Desktop",
        true,
        &[
            &Item::about(app, Some("关于米家Desktop"), None)?,
            &Item::separator(app)?,
            &MenuItem::with_id(app, "mac-settings", "设置…", true, Some("Cmd+,"))?,
            &Item::separator(app)?,
            &Item::services(app, Some("服务"))?,
            &Item::separator(app)?,
            &Item::hide(app, Some("隐藏米家Desktop"))?,
            &Item::hide_others(app, Some("隐藏其他"))?,
            &Item::show_all(app, Some("全部显示"))?,
            &Item::separator(app)?,
            &Item::quit(app, Some("退出米家Desktop"))?,
        ],
    )?;
    let edit = Submenu::with_items(
        app,
        "编辑",
        true,
        &[
            &Item::undo(app, Some("撤销"))?,
            &Item::redo(app, Some("重做"))?,
            &Item::separator(app)?,
            &Item::cut(app, Some("剪切"))?,
            &Item::copy(app, Some("复制"))?,
            &Item::paste(app, Some("粘贴"))?,
            &Item::select_all(app, Some("全选"))?,
        ],
    )?;
    let windows = Submenu::with_id_and_items(
        app,
        WINDOW_SUBMENU_ID,
        "窗口",
        true,
        &[
            &Item::minimize(app, Some("最小化"))?,
            &Item::maximize(app, Some("缩放"))?,
            &Item::fullscreen(app, Some("切换全屏"))?,
            &Item::separator(app)?,
            &Item::close_window(app, Some("关闭窗口"))?,
        ],
    )?;
    Menu::with_items(app, &[&app_menu, &edit, &windows])
}

pub(super) fn template() -> Image<'static> {
    // Use the existing blue tile as an alpha mask. The white mark becomes
    // transparent and AppKit supplies the foreground color in both appearances.
    let icon = tauri::include_image!("icons/32x32.png");
    let mut pixels = icon.rgba().to_vec();
    for pixel in pixels.chunks_exact_mut(4) {
        let coverage = u16::from(255 - pixel[0]).min(196);
        pixel[3] = (u16::from(pixel[3]) * coverage / 196) as u8;
        pixel[..3].fill(0);
    }
    Image::new_owned(pixels, icon.width(), icon.height())
}

struct Options {
    login: CheckMenuItem<Wry>,
    usage: CheckMenuItem<Wry>,
}

pub(super) fn status_menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let item = |id, label| MenuItem::with_id(app, id, label, true, None::<&str>);
    let options = Options {
        login: CheckMenuItem::with_id(
            app,
            "mac-login",
            "登录时启动",
            true,
            app.autolaunch().is_enabled().unwrap_or(false),
            None::<&str>,
        )?,
        usage: CheckMenuItem::with_id(
            app,
            "mac-usage",
            "在菜单栏显示硬件用量",
            true,
            app.state::<Runtime>()
                .settings
                .desktop_options()
                .menu_bar_usage,
            None::<&str>,
        )?,
    };
    let menu = Menu::with_items(
        app,
        &[
            &item("open", "打开米家Desktop")?,
            &item("monitor", "进入监控")?,
            &item("settings", "设置…")?,
            &PredefinedMenuItem::separator(app)?,
            &options.usage,
            &options.login,
            &PredefinedMenuItem::separator(app)?,
            &item("exit", "退出米家Desktop")?,
        ],
    )?;
    app.manage(options);
    Ok(menu)
}

pub(super) fn update_login_check(app: &AppHandle, enabled: bool) {
    if let Some(options) = app.try_state::<Options>() {
        let _ = options.login.set_checked(enabled);
    }
}

pub(super) fn can_register(path: &std::path::Path) -> bool {
    // A mounted DMG or a translocated app will be gone at the next login.
    // auto-launch serializes the executable path as unescaped XML.
    !path.starts_with("/Volumes")
        && !path
            .components()
            .any(|part| part.as_os_str() == "AppTranslocation")
        && path.to_str().is_some_and(|s| !s.contains(['<', '>', '&']))
}

pub(super) fn validate_registration() -> Result<()> {
    if std::env::current_exe().is_ok_and(|path| can_register(&path)) {
        Ok(())
    } else {
        Err(AppError::new(
            "autostart",
            "请先将米家Desktop 拖入“应用程序”并重新打开，再启用登录时启动。",
            false,
        ))
    }
}

pub(super) fn toggle(app: &AppHandle, id: &str) {
    let options = app.state::<Options>();
    let runtime = app.state::<Runtime>();
    let result = match id {
        "mac-login" => {
            let result = options
                .login
                .is_checked()
                .map_err(crate::app_settings::storage)
                .and_then(|checked| super::set_autostart(app, checked));
            update_login_check(app, app.autolaunch().is_enabled().unwrap_or(false));
            let _ = app.emit_to("main", "application-settings-changed", ());
            result
        }
        "mac-usage" => {
            let result = options
                .usage
                .is_checked()
                .map_err(crate::app_settings::storage)
                .and_then(|checked| {
                    runtime
                        .settings
                        .change_desktop_option(DesktopOption::MenuBarUsage, checked)
                });
            let _ = options
                .usage
                .set_checked(runtime.settings.desktop_options().menu_bar_usage);
            result
        }
        _ => return,
    };
    if let Err(error) = result {
        app.dialog()
            .message(error.message)
            .title("米家Desktop")
            .show(|_| {});
    }
}

pub(super) fn refresh_usage(app: &AppHandle, enabled: bool, previous: &mut Option<String>) {
    let title = enabled.then(crate::plugins::menu_bar_usage).flatten();
    if *previous == title {
        return;
    }
    if let Some(tray) = app.tray_by_id("mijia-main") {
        if tray.set_title(title.as_deref()).is_ok() {
            *previous = title;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_bar_template_has_visible_and_transparent_pixels() {
        let icon = template();
        let mut alpha = icon.rgba().chunks_exact(4).map(|pixel| pixel[3]);
        assert!(alpha.clone().any(|a| a == 255) && alpha.any(|a| a == 0));
    }

    #[test]
    fn login_requires_a_stable_executable_path() {
        assert!(can_register(
            "/Applications/米家Desktop.app/Contents/MacOS/mijia-desktop".as_ref()
        ));
        assert!(!can_register(
            "/Volumes/米家Desktop/米家Desktop.app".as_ref()
        ));
        assert!(!can_register(
            "/private/var/folders/xx/AppTranslocation/id/d/米家Desktop.app".as_ref()
        ));
        assert!(!can_register(
            "/Users/Test & Example/Apps/米家Desktop.app".as_ref()
        ));
    }
}
