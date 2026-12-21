//! The menu bar on Mac and Windows: File (shows, script import), Edit, View
//! (script, Stage view, notes, following the script, text size), Window and
//! Help. On the Mac, Sparkle adds "Check for Updates…" under About (sparkle.rs):
//! it must add to this menu, never replace it.
//!
//! Choosing an item sends a `menu` event with its id to the page, which does
//! the work, so menu items and the page's own buttons behave the same. The page
//! tells the menu what is possible (see [`MenuState`]), to grey out the rest.

use serde::Deserialize;
use tauri::menu::{CheckMenuItem, CheckMenuItemBuilder, MenuBuilder, MenuItem, MenuItemBuilder, SubmenuBuilder};
use tauri::{AppHandle, Emitter, Manager, Wry};
use tauri_plugin_opener::OpenerExt;

const HELP_URL: &str = "https://ericdano.github.io/Theater-Show-View-support/";
const COFFEE_URL: &str = "https://buymeacoffee.com/ericdannewitz";

/// Items whose state follows the page.
pub struct Items {
    new_show: MenuItem<Wry>,
    open_show: MenuItem<Wry>,
    save_show: MenuItem<Wry>,
    save_show_as: MenuItem<Wry>,
    import_script: MenuItem<Wry>,
    follow: CheckMenuItem<Wry>,
}

/// What the page can do right now.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MenuState {
    pub manages_shows: bool,
    pub can_save: bool,
    pub can_import: bool,
    pub can_follow: bool,
    pub following: bool,
}

pub fn install(app: &AppHandle) -> tauri::Result<()> {
    let item = |id: &str, text: &str, key: &str| MenuItemBuilder::with_id(id, text).accelerator(key).build(app);
    let new_show = item("new_show", "New Show…", "CmdOrCtrl+N")?;
    let open_show = item("open_show", "Open Show…", "CmdOrCtrl+O")?;
    let save_show = item("save_show", "Save Show", "CmdOrCtrl+S")?;
    let save_show_as = item("save_show_as", "Save Show As…", "CmdOrCtrl+Shift+S")?;
    let import_script = item("import_script", "Import Script…", "CmdOrCtrl+I")?;
    let follow = CheckMenuItemBuilder::with_id("follow_script", "Follow the Script").accelerator("CmdOrCtrl+Shift+L").build(app)?;
    let settings = item("settings", if cfg!(target_os = "macos") { "Settings…" } else { "Settings" }, "CmdOrCtrl+,")?;

    let mut file = SubmenuBuilder::new(app, "File")
        .item(&new_show)
        .item(&open_show)
        .separator()
        .item(&save_show)
        .item(&save_show_as)
        .separator()
        .item(&import_script);
    if cfg!(target_os = "macos") {
        file = file.separator().close_window();
    } else {
        file = file.separator().item(&settings).separator().quit_with_text("Exit");
    }
    let edit = SubmenuBuilder::new(app, "Edit").undo().redo().separator().cut().copy().paste().select_all().build()?;
    let mut view = SubmenuBuilder::new(app, "View")
        .item(&item("view_script", "Script", "CmdOrCtrl+Shift+P")?)
        .item(&item("view_stage", "Stage View", "CmdOrCtrl+Shift+F")?)
        .item(&item("view_notes", "Stage Crew Notes", "CmdOrCtrl+Shift+N")?)
        .item(&item("view_sidebar", "Device List", "CmdOrCtrl+B")?)
        .separator()
        .item(&follow)
        .separator()
        .item(&item("zoom_reset", "Actual Size", "CmdOrCtrl+0")?)
        .item(&item("zoom_in", "Make Text Bigger", "CmdOrCtrl+=")?)
        .item(&item("zoom_out", "Make Text Smaller", "CmdOrCtrl+-")?);
    if cfg!(target_os = "macos") {
        view = view.separator().fullscreen();
    }

    let mut menu = MenuBuilder::new(app);
    if cfg!(target_os = "macos") {
        let name = app.package_info().name.clone();
        let app_menu = SubmenuBuilder::new(app, &name)
            .about(None)
            .separator()
            .item(&settings)
            .separator()
            .services()
            .separator()
            .hide()
            .hide_others()
            .show_all()
            .separator()
            .quit()
            .build()?;
        menu = menu.item(&app_menu);
    }
    menu = menu.item(&file.build()?).item(&edit).item(&view.build()?);
    if cfg!(target_os = "macos") {
        menu = menu.item(
            &SubmenuBuilder::new(app, "Window").minimize().maximize().separator().bring_all_to_front().build()?,
        );
    }
    let help = SubmenuBuilder::new(app, "Help")
        .item(&MenuItemBuilder::with_id("help", "Theater Show View Help").build(app)?)
        .separator()
        .item(&MenuItemBuilder::with_id("coffee", "Support This Project: Buy Me a Coffee").build(app)?)
        .build()?;
    menu = menu.item(&help);
    app.set_menu(menu.build()?)?;
    app.on_menu_event(|app, e| {
        if e.id() == "help" {
            let _ = app.opener().open_url(HELP_URL, None::<&str>);
        } else if e.id() == "coffee" {
            let _ = app.opener().open_url(COFFEE_URL, None::<&str>);
        } else {
            let _ = app.emit("menu", e.id().0.as_str());
        }
    });
    app.manage(Items { new_show, open_show, save_show, save_show_as, import_script, follow });
    Ok(())
}

/// Grey out what the page can't do now, and tick Follow the Script.
pub fn update(app: &AppHandle, s: &MenuState) {
    let Some(items) = app.try_state::<Items>() else { return };
    let _ = items.new_show.set_enabled(s.manages_shows);
    let _ = items.open_show.set_enabled(s.manages_shows);
    let _ = items.save_show.set_enabled(s.can_save);
    let _ = items.save_show_as.set_enabled(s.manages_shows);
    let _ = items.import_script.set_enabled(s.can_import);
    let _ = items.follow.set_enabled(s.can_follow || s.following);
    let _ = items.follow.set_checked(s.following);
}
