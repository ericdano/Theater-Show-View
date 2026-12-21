//! macOS auto-update through Sparkle, like TheaterTalk Server.
//!
//! (Windows uses `tauri-plugin-updater`, see `updater.rs`.)
//!
//! `scripts/build-mac.sh` puts Sparkle.framework in the app bundle; it is
//! loaded at run time, so `tauri dev` and builds without it simply have no
//! updater. Sparkle reads its settings from the Info.plist keys in
//! `Info.macos.plist`: it checks the appcast on the latest GitHub release every
//! hour, and an update is only installed when someone clicks Install (or, if
//! they ticked "automatically download and install", when the app quits).
//! Installing restarts the app, so background checks are skipped while other
//! apps are connected to this one's server: the prompt never appears for that
//! mid-show.

use std::cell::OnceCell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, Bool, NSObject, NSObjectProtocol};
use objc2::{AnyThread, define_class, msg_send};
use objc2_foundation::{NSBundle, NSError, NSString, ns_string};
use tauri::menu::{Menu, MenuItem};
use tauri::{AppHandle, Runtime};

const MENU_ID: &str = "check-for-updates";

/// `SPUUpdateCheck.updatesInBackground`
const CHECK_IN_BACKGROUND: isize = 1;

/// Returns true while an update must not interrupt (apps are connected).
static BUSY: OnceLock<Box<dyn Fn() -> bool + Send + Sync>> = OnceLock::new();

/// Set once Sparkle is running.
static RUNNING: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// The `SPUStandardUpdaterController` (main thread only, kept for the app's lifetime).
    static CONTROLLER: OnceCell<Retained<AnyObject>> = const { OnceCell::new() };
    /// Sparkle holds its delegate weakly, so it is kept here.
    static DELEGATE: OnceCell<Retained<UpdaterDelegate>> = const { OnceCell::new() };
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "TheaterShowViewUpdaterDelegate"]
    struct UpdaterDelegate;

    unsafe impl NSObjectProtocol for UpdaterDelegate {}

    impl UpdaterDelegate {
        /// `-[SPUUpdaterDelegate updater:mayPerformUpdateCheck:error:]`
        #[unsafe(method(updater:mayPerformUpdateCheck:error:))]
        fn may_perform_update_check(&self, _updater: &AnyObject, check: isize, error: *mut *mut NSError) -> Bool {
            if check != CHECK_IN_BACKGROUND || !BUSY.get().is_some_and(|busy| busy()) {
                return Bool::YES;
            }
            log::info!("update check skipped: apps are connected");
            if !error.is_null() {
                let e = NSError::new(1, ns_string!("com.cueview2.app.updates"));
                // SAFETY: Sparkle passes a valid `NSError * __autoreleasing *`.
                unsafe { *error = Retained::autorelease_ptr(e) };
            }
            Bool::NO
        }
    }
);

impl UpdaterDelegate {
    fn new() -> Retained<Self> {
        // SAFETY: plain NSObject subclass without ivars.
        unsafe { msg_send![Self::alloc(), init] }
    }
}

/// Load Sparkle from the app bundle, start the updater and add "Check for
/// Updates…" to the app menu. Call on the main thread (Tauri's `setup`).
/// `busy` says when background checks must wait.
pub fn start<R: Runtime>(app: &AppHandle<R>, busy: impl Fn() -> bool + Send + Sync + 'static) {
    let Some(class) = load_sparkle() else {
        log::info!("Sparkle.framework not in the app bundle: no auto-update");
        return;
    };
    let _ = BUSY.set(Box::new(busy));
    let delegate = UpdaterDelegate::new();
    // SAFETY: -[SPUStandardUpdaterController initWithStartingUpdater:updaterDelegate:userDriverDelegate:]
    let controller: Retained<AnyObject> = unsafe {
        let alloc: Allocated<AnyObject> = msg_send![class, alloc];
        msg_send![
            alloc,
            initWithStartingUpdater: Bool::YES,
            updaterDelegate: &*delegate,
            userDriverDelegate: None::<&AnyObject>
        ]
    };
    DELEGATE.with(|d| d.set(delegate).ok());
    CONTROLLER.with(|c| c.set(controller).ok());
    RUNNING.store(true, Ordering::Relaxed);
    if let Err(e) = add_menu_item(app) {
        log::warn!("could not add Check for Updates to the menu: {e}");
    }
}

fn load_sparkle() -> Option<&'static AnyClass> {
    let frameworks = NSBundle::mainBundle().privateFrameworksPath()?;
    let path: Retained<NSString> = frameworks.stringByAppendingPathComponent(ns_string!("Sparkle.framework"));
    let bundle = NSBundle::bundleWithPath(&path)?;
    // SAFETY: loads our own bundled, signed copy of Sparkle.
    if !unsafe { bundle.load() } {
        log::warn!("could not load Sparkle.framework");
        return None;
    }
    AnyClass::get(c"SPUStandardUpdaterController")
}

/// "Check for Updates…" under About in the app menu, added to the menu bar the
/// app already has (see `menu.rs`); the default menu only if there is none.
fn add_menu_item<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let menu = match app.menu() {
        Some(m) => m,
        None => {
            let m = Menu::default(app)?;
            app.set_menu(m.clone())?;
            m
        }
    };
    if let Some(app_menu) = menu.items()?.first().and_then(|i| i.as_submenu().cloned()) {
        let item = MenuItem::with_id(app, MENU_ID, "Check for Updates…", true, None::<&str>)?;
        app_menu.insert(&item, 1)?;
    }
    app.on_menu_event(|app, event| {
        if event.id() == MENU_ID {
            let _ = app.run_on_main_thread(check_for_updates);
        }
    });
    Ok(())
}

/// Whether the updater runs (Sparkle.framework was found and loaded).
pub fn available() -> bool {
    RUNNING.load(Ordering::Relaxed)
}

/// Turn the hourly background check on or off (Settings). Main thread only.
pub fn set_automatic_checks(on: bool) {
    CONTROLLER.with(|c| {
        if let Some(controller) = c.get() {
            // SAFETY: -[SPUStandardUpdaterController updater], -[SPUUpdater setAutomaticallyChecksForUpdates:]
            unsafe {
                let updater: Retained<AnyObject> = msg_send![&**controller, updater];
                let _: () = msg_send![&*updater, setAutomaticallyChecksForUpdates: Bool::new(on)];
            }
        }
    });
}

/// Show Sparkle's "Check for Updates" window. Main thread only.
pub fn check_for_updates() {
    CONTROLLER.with(|c| {
        if let Some(controller) = c.get() {
            // SAFETY: -[SPUStandardUpdaterController checkForUpdates:]
            let _: () = unsafe { msg_send![&**controller, checkForUpdates: None::<&AnyObject>] };
        }
    });
}
