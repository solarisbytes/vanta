use crate::commands;
use crate::core::i18n::{self, with_language, Language};
use crate::core::manager::CoreManager;
use crate::core::models::RuntimeStatus;
use crate::core::profile_store;
use crate::t;
#[cfg(target_os = "macos")]
use objc2::{DefinedClass, MainThreadOnly};
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;
#[cfg(target_os = "macos")]
use std::time::Instant;
#[cfg(target_os = "macos")]
use tauri::image::Image;
#[cfg(not(target_os = "macos"))]
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
#[cfg(not(target_os = "macos"))]
use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};
use tauri::{tray::TrayIconBuilder, AppHandle, Emitter, Manager, Wry};

const TRAY_ID: &str = "main-tray";

/// Language currently applied to the tray. Kept in Tauri-managed state so the
/// synchronous menu rebuilds triggered by status changes always use the latest
/// language without waiting on CoreManager's async UI-state lock.
struct TrayLanguageState(Mutex<Language>);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrayProxySummary {
    pub node_name: Option<String>,
    pub delay_ms: Option<u32>,
}

#[derive(Clone, Debug, Default)]
struct TrayTrafficData {
    upload: u64,
    download: u64,
}

#[derive(Default)]
struct TrayViewData {
    status: Option<RuntimeStatus>,
    summary: TrayProxySummary,
    traffic: TrayTrafficData,
    tray_speed_enabled: bool,
    /// Last speed row text pushed to the menu, used to skip redundant updates.
    applied_speed_text: Option<String>,
    /// Last macOS menu bar title applied to the status item (`None` when the
    /// title is hidden or the last application failed and should be retried).
    #[cfg(target_os = "macos")]
    applied_title: Option<String>,
    #[cfg(not(target_os = "macos"))]
    speed_item: Option<MenuItem<Wry>>,
}

#[cfg(target_os = "macos")]
struct MacosNativeTrayMenu {
    // Keep the muda menu alive on the main thread so its NSMenu and delegate
    // remain valid for as long as NSStatusItem references it. Holding all item
    // handles lets us mutate text/checked/enabled state in-place without
    // replacing NSMenu (which would cancel tracking if the menu is open).
    _menu: muda::Menu,
    status_item: muda::MenuItem,
    summary_item: muda::MenuItem,
    speed_item: muda::MenuItem,
    show_item: muda::MenuItem,
    mode_rule: muda::CheckMenuItem,
    mode_global: muda::CheckMenuItem,
    mode_direct: muda::CheckMenuItem,
    toggle_system_proxy: muda::CheckMenuItem,
    toggle_tun: muda::CheckMenuItem,
    test_delay: muda::MenuItem,
    refresh_subscription: muda::MenuItem,
    copy_env: muda::MenuItem,
    restart_core: muda::MenuItem,
    quit_item: muda::MenuItem,
}

#[cfg(target_os = "macos")]
impl MacosNativeTrayMenu {
    fn ns_menu_ptr(&self) -> *mut objc2_app_kit::NSMenu {
        use muda::ContextMenu as _;
        self._menu.ns_menu().cast::<objc2_app_kit::NSMenu>()
    }

    fn apply_snapshot(&self, snapshot: &TrayMenuSnapshot) {
        with_language(snapshot.language, || {
            self.status_item.set_text(&snapshot.status_text);
            self.summary_item.set_text(&snapshot.summary_text);
            self.speed_item.set_text(&snapshot.traffic_text);
            self.show_item.set_text(&t!("tray.openMain"));
            self.mode_rule.set_text(&t!("tray.modeRule"));
            self.mode_rule.set_checked(snapshot.mode == "rule");
            self.mode_global.set_text(&t!("tray.modeGlobal"));
            self.mode_global.set_checked(snapshot.mode == "global");
            self.mode_direct.set_text(&t!("tray.modeDirect"));
            self.mode_direct.set_checked(snapshot.mode == "direct");
            self.toggle_system_proxy.set_text(&t!("tray.systemProxy"));
            self.toggle_system_proxy.set_checked(snapshot.system_proxy);
            self.toggle_tun.set_text(&t!("common.tunInterface"));
            self.toggle_tun.set_checked(snapshot.tun);
            self.test_delay.set_text(&t!("tray.testDelay"));
            self.test_delay.set_enabled(snapshot.running);
            self.refresh_subscription
                .set_text(&t!("tray.refreshSubscription"));
            self.copy_env.set_text(&t!("tray.copyProxyEnv"));
            self.restart_core.set_text(&t!("tray.restartCore"));
            self.quit_item.set_text(&t!("tray.quit"));
        });
    }
}

#[cfg(target_os = "macos")]
thread_local! {
    static MACOS_NATIVE_TRAY_MENU: std::cell::RefCell<Option<MacosNativeTrayMenu>> =
        const { std::cell::RefCell::new(None) };
}

/// Latest proxy snapshot pushed by the UI. Kept in synchronous Tauri state so
/// menu rebuilds never block on (or race with) CoreManager's async locks.
struct TrayViewState(Mutex<TrayViewData>);

fn current_language(app: &AppHandle) -> Language {
    app.try_state::<TrayLanguageState>()
        .map(|state| {
            *state
                .0
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
        })
        .unwrap_or(Language::ZhCn)
}

fn format_status_text(language: Language, running: bool, mode: &str) -> String {
    with_language(language, || {
        if running {
            format!("{} ({})", t!("tray.runningPrefix"), mode.to_uppercase())
        } else {
            t!("tray.stopped")
        }
    })
}

fn format_proxy_summary(language: Language, running: bool, summary: &TrayProxySummary) -> String {
    with_language(language, || {
        let Some(node) = summary
            .node_name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
        else {
            return if running {
                t!("tray.proxyIdle")
            } else {
                t!("tray.proxyNotSelected")
            };
        };
        if node == "DIRECT" {
            return t!("tray.proxyDirect");
        }
        match summary.delay_ms {
            None => format!("{node} · {}", t!("tray.delayUntested")),
            Some(0) => format!("{node} · {}", t!("tray.delayTimeout")),
            Some(ms) => format!("{node} · {ms} ms"),
        }
    })
}

fn format_speed(bytes_per_sec: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if bytes_per_sec == 0 {
        return "0 B/s".to_string();
    }
    let mut value = bytes_per_sec as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{value:.0} {}/s", UNITS[unit])
    } else {
        format!("{value:.1} {}/s", UNITS[unit])
    }
}

/// Formats a rate into a fixed 4-character numeric field plus a single-letter
/// unit (e.g. ` 512B`, `1.02K`, ` 100M`). Every value has the exact same
/// character count so the menu bar item never changes width as traffic
/// fluctuates.
#[cfg(any(target_os = "macos", test))]
fn format_speed_fixed(bytes_per_sec: u64) -> String {
    const UNITS: [&str; 5] = ["B", "K", "M", "G", "T"];
    let mut value = bytes_per_sec as f64;
    let mut unit = 0;
    while value >= 999.5 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    // Whole bytes and three-digit unit values use no decimals; below that the
    // field stays 4 characters by trading a decimal for a digit.
    let mut numeric = if unit == 0 || value >= 99.95 {
        format!("{value:.0}")
    } else if value >= 9.995 {
        format!("{value:.1}")
    } else {
        format!("{value:.2}")
    };
    // Defensive clamp: the thresholds above already bound this to 4 chars.
    if numeric.len() > 4 {
        numeric = "999".to_string();
    }
    format!("{numeric:>4}{}", UNITS[unit])
}

fn format_traffic_rates(upload: u64, download: u64) -> String {
    format!("↓ {} · ↑ {}", format_speed(download), format_speed(upload))
}

#[cfg(any(target_os = "macos", test))]
fn format_tray_title(upload: u64, download: u64) -> String {
    format!(
        "↓{} ↑{}",
        format_speed_fixed(download),
        format_speed_fixed(upload)
    )
}

/// Records `next` when it differs from `applied` and returns it so callers only
/// forward actual changes to the native menu item.
fn take_speed_text_change(applied: &mut Option<String>, next: String) -> Option<String> {
    if applied.as_deref() == Some(next.as_str()) {
        return None;
    }
    *applied = Some(next.clone());
    Some(next)
}

/// Same dedupe as [`take_speed_text_change`] for the optional macOS tray title,
/// where `None` means the title is hidden.
#[cfg(target_os = "macos")]
fn take_title_change(applied: &mut Option<String>, next: Option<String>) -> Option<Option<String>> {
    if *applied == next {
        return None;
    }
    *applied = next.clone();
    Some(next)
}

struct TrayMenuSnapshot {
    language: Language,
    mode: String,
    running: bool,
    system_proxy: bool,
    tun: bool,
    status_text: String,
    summary_text: String,
    traffic_text: String,
}

impl TrayMenuSnapshot {
    fn from_state(
        status: Option<&RuntimeStatus>,
        language: Language,
        summary: &TrayProxySummary,
        traffic: &TrayTrafficData,
    ) -> Self {
        let mode = status
            .map(|s| s.observed_mode.clone())
            .unwrap_or_else(|| "rule".to_string());
        let running = status.map(|s| s.core_running).unwrap_or(false);
        let system_proxy = status.map(|s| s.system_proxy).unwrap_or(false);
        let tun = status.map(|s| s.tun_enabled).unwrap_or(false);
        let status_text = format_status_text(language, running, &mode);
        let summary_text = format_proxy_summary(language, running, summary);
        let traffic_text = format_traffic_rates(traffic.upload, traffic.download);

        Self {
            language,
            mode,
            running,
            system_proxy,
            tun,
            status_text,
            summary_text,
            traffic_text,
        }
    }
}

#[cfg(target_os = "macos")]
fn build_macos_native_menu(
    snapshot: &TrayMenuSnapshot,
) -> Result<MacosNativeTrayMenu, muda::Error> {
    with_language(snapshot.language, || {
        let status_item =
            muda::MenuItem::with_id("status_label", &snapshot.status_text, false, None);
        let summary_item =
            muda::MenuItem::with_id("proxy_summary", &snapshot.summary_text, false, None);
        let speed_item =
            muda::MenuItem::with_id("traffic_speed", &snapshot.traffic_text, false, None);
        let show_item = muda::MenuItem::with_id("show", &t!("tray.openMain"), true, None);
        let sep1 = muda::PredefinedMenuItem::separator();

        let mode_rule = muda::CheckMenuItem::with_id(
            "mode_rule",
            &t!("tray.modeRule"),
            true,
            snapshot.mode == "rule",
            None,
        );
        let mode_global = muda::CheckMenuItem::with_id(
            "mode_global",
            &t!("tray.modeGlobal"),
            true,
            snapshot.mode == "global",
            None,
        );
        let mode_direct = muda::CheckMenuItem::with_id(
            "mode_direct",
            &t!("tray.modeDirect"),
            true,
            snapshot.mode == "direct",
            None,
        );

        let sep2 = muda::PredefinedMenuItem::separator();
        let toggle_system_proxy = muda::CheckMenuItem::with_id(
            "toggle_system_proxy",
            &t!("tray.systemProxy"),
            true,
            snapshot.system_proxy,
            None,
        );
        let toggle_tun = muda::CheckMenuItem::with_id(
            "toggle_tun",
            &t!("common.tunInterface"),
            true,
            snapshot.tun,
            None,
        );
        let test_delay =
            muda::MenuItem::with_id("test_delay", &t!("tray.testDelay"), snapshot.running, None);
        let refresh_subscription = muda::MenuItem::with_id(
            "refresh_subscription",
            &t!("tray.refreshSubscription"),
            true,
            None,
        );

        let sep3 = muda::PredefinedMenuItem::separator();
        let copy_env =
            muda::MenuItem::with_id("copy_proxy_env", &t!("tray.copyProxyEnv"), true, None);
        let restart_core =
            muda::MenuItem::with_id("restart_core", &t!("tray.restartCore"), true, None);

        let sep4 = muda::PredefinedMenuItem::separator();
        let quit_item = muda::MenuItem::with_id("quit", &t!("tray.quit"), true, None);

        let menu = muda::Menu::with_items(&[
            &status_item,
            &summary_item,
            &speed_item,
            &show_item,
            &sep1,
            &mode_rule,
            &mode_global,
            &mode_direct,
            &sep2,
            &toggle_system_proxy,
            &toggle_tun,
            &test_delay,
            &refresh_subscription,
            &sep3,
            &copy_env,
            &restart_core,
            &sep4,
            &quit_item,
        ])?;
        Ok(MacosNativeTrayMenu {
            _menu: menu,
            status_item,
            summary_item,
            speed_item,
            show_item,
            mode_rule,
            mode_global,
            mode_direct,
            toggle_system_proxy,
            toggle_tun,
            test_delay,
            refresh_subscription,
            copy_env,
            restart_core,
            quit_item,
        })
    })
}

/// Hide `tray-icon`'s `TaoTrayTarget` overlay view so status bar clicks are
/// handled by the local click monitor instead of tray-icon's own view.
#[cfg(target_os = "macos")]
fn hide_macos_tray_click_overlay(
    status_item: &objc2_app_kit::NSStatusItem,
    mtm: objc2_foundation::MainThreadMarker,
) {
    let Some(button) = status_item.button(mtm) else {
        return;
    };
    for subview in button.subviews() {
        if subview.class().name().to_str() == Ok("TaoTrayTarget") {
            subview.setHidden(true);
        }
    }
}

#[cfg(target_os = "macos")]
fn is_macos_app_bundle_extension(extension: Option<&str>) -> bool {
    extension.is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MacosTrayLeftClickAction {
    ShowMainWindow,
    ShowMenu,
    Ignore,
}

/// Decide how a left click on the status item should behave.
///
/// Control-click is the macOS context-menu gesture. Shift/Option/Command
/// modified clicks pass through to AppKit/system handling (Command-drag
/// rearranges menu bar items). An unmodified click focuses the main window
/// when it is visible/minimized, and opens the tray menu when the window is
/// hidden in the tray (closed window or silent start).
#[cfg(target_os = "macos")]
fn macos_tray_left_click_action(
    modifiers: objc2_app_kit::NSEventModifierFlags,
    main_window_visible: bool,
) -> MacosTrayLeftClickAction {
    use objc2_app_kit::NSEventModifierFlags;

    if modifiers.intersects(
        NSEventModifierFlags::Shift | NSEventModifierFlags::Option | NSEventModifierFlags::Command,
    ) {
        MacosTrayLeftClickAction::Ignore
    } else if modifiers.contains(NSEventModifierFlags::Control) || !main_window_visible {
        MacosTrayLeftClickAction::ShowMenu
    } else {
        MacosTrayLeftClickAction::ShowMainWindow
    }
}

#[cfg(target_os = "macos")]
type MacosTrayClickMonitorBlock = block2::RcBlock<
    dyn Fn(std::ptr::NonNull<objc2_app_kit::NSEvent>) -> *mut objc2_app_kit::NSEvent,
>;

#[cfg(target_os = "macos")]
struct MacosTrayMenuObserverIvars {
    status_item: objc2::rc::Retained<objc2_app_kit::NSStatusItem>,
}

#[cfg(target_os = "macos")]
objc2::define_class!(
    // SAFETY: NSObject subclass without custom dealloc; ivars stay on main thread.
    #[unsafe(super(objc2_foundation::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = MacosTrayMenuObserverIvars]
    struct MacosTrayMenuObserver;

    impl MacosTrayMenuObserver {
        #[unsafe(method(menuDidBeginTracking:))]
        fn menu_did_begin_tracking(&self, _notification: &objc2_foundation::NSNotification) {
            MACOS_TRAY_MENU_TRACKING.with(|tracking| tracking.set(true));
            invalidate_macos_tray_menu_timer();
        }

        #[unsafe(method(menuDidEndTracking:))]
        fn menu_did_end_tracking(&self, _notification: &objc2_foundation::NSNotification) {
            detach_macos_tray_menu(&self.ivars().status_item);
            MACOS_TRAY_MENU_TRACKING.with(|tracking| tracking.set(false));
            invalidate_macos_tray_menu_timer();
        }
    }
);

#[cfg(target_os = "macos")]
impl MacosTrayMenuObserver {
    fn new(
        mtm: objc2_foundation::MainThreadMarker,
        status_item: objc2::rc::Retained<objc2_app_kit::NSStatusItem>,
    ) -> objc2::rc::Retained<Self> {
        use objc2::msg_send;
        let this = Self::alloc(mtm).set_ivars(MacosTrayMenuObserverIvars { status_item });
        unsafe { msg_send![super(this), init] }
    }
}

// Keep the installed local event monitor (and its block) alive for the app
// lifetime; the monitor is never removed while the tray icon exists.
#[cfg(target_os = "macos")]
thread_local! {
    static MACOS_TRAY_CLICK_MONITOR: std::cell::RefCell<
        Option<(
            MacosTrayClickMonitorBlock,
            objc2::rc::Retained<objc2::runtime::AnyObject>,
        )>,
    > = const { std::cell::RefCell::new(None) };
    static MACOS_TRAY_MENU_OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static MACOS_TRAY_MENU_TRACKING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static MACOS_TRAY_MENU_OBSERVER: std::cell::RefCell<
        Option<objc2::rc::Retained<MacosTrayMenuObserver>>,
    > = const { std::cell::RefCell::new(None) };
    static MACOS_TRAY_MENU_TIMER: std::cell::RefCell<
        Option<objc2::rc::Retained<objc2_foundation::NSTimer>>,
    > = const { std::cell::RefCell::new(None) };
}

#[cfg(target_os = "macos")]
fn invalidate_macos_tray_menu_timer() {
    MACOS_TRAY_MENU_TIMER.with(|slot| {
        if let Some(timer) = slot.borrow_mut().take() {
            timer.invalidate();
        }
    });
}

#[cfg(target_os = "macos")]
fn detach_macos_tray_menu(status_item: &objc2_app_kit::NSStatusItem) {
    status_item.setMenu(None);
    MACOS_TRAY_MENU_OPEN.with(|open| open.set(false));
}

/// Whether `event` targets this process's status bar item or one of its
/// replicas (secondary displays / fullscreen menu bar hosts). With no
/// permanent `NSMenu` bound to the status item, clicks reach the app's normal
/// event queue; this app registers exactly one tray item, so any StatusBar
/// window in the process belongs to it.
#[cfg(target_os = "macos")]
fn is_tray_status_bar_event(
    event: &objc2_app_kit::NSEvent,
    button: &objc2_app_kit::NSStatusBarButton,
) -> bool {
    use objc2_foundation::MainThreadMarker;

    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let Some(event_window) = event.window(mtm) else {
        return false;
    };
    let matches_button_window = button
        .window()
        .is_some_and(|button_window| std::ptr::eq(&*event_window, &*button_window));
    matches_button_window
        || event_window
            .class()
            .name()
            .to_str()
            .is_ok_and(|name| name.contains("StatusBar"))
}

/// Temporarily bind the native menu to `NSStatusItem.menu` so the *actual*
/// mouse event we are currently monitoring is dispatched to AppKit's native
/// status-item menu handling. The menu is detached again when
/// `NSMenuDidEndTrackingNotification` fires, keeping subsequent left clicks on
/// the normal event path.
///
/// This avoids synthetic `performClick` menu presentation, which can fail while
/// the app is an inactive accessory app (e.g. after the main window is hidden
/// to the tray).
#[cfg(target_os = "macos")]
fn attach_macos_tray_menu_for_click(
    status_item: &objc2::rc::Retained<objc2_app_kit::NSStatusItem>,
    mtm: objc2_foundation::MainThreadMarker,
) {
    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_app_kit::{NSMenuDidBeginTrackingNotification, NSMenuDidEndTrackingNotification};
    use objc2_foundation::NSNotificationCenter;

    if MACOS_TRAY_MENU_OPEN.with(|open| open.get()) {
        return;
    }

    let menu = MACOS_NATIVE_TRAY_MENU.with(|slot| {
        let slot = slot.borrow();
        let native = slot.as_ref()?;
        let ptr = native.ns_menu_ptr();
        if ptr.is_null() {
            None
        } else {
            unsafe { Retained::retain(ptr) }
        }
    });
    let Some(menu) = menu else {
        return;
    };
    if status_item.menu(mtm).is_some() {
        return;
    }

    let menu_object: &AnyObject = menu.as_ref();
    let observer = MacosTrayMenuObserver::new(mtm, status_item.clone());
    let center = NSNotificationCenter::defaultCenter();
    unsafe {
        center.addObserver_selector_name_object(
            observer.as_ref(),
            objc2::sel!(menuDidBeginTracking:),
            Some(NSMenuDidBeginTrackingNotification),
            Some(menu_object),
        );
        center.addObserver_selector_name_object(
            observer.as_ref(),
            objc2::sel!(menuDidEndTracking:),
            Some(NSMenuDidEndTrackingNotification),
            Some(menu_object),
        );
    }
    MACOS_TRAY_MENU_OBSERVER.with(|slot| {
        if let Some(previous) = slot.borrow_mut().replace(observer) {
            unsafe { NSNotificationCenter::defaultCenter().removeObserver(previous.as_ref()) };
        }
    });

    // Safety net: if the event doesn't actually start menu tracking (e.g. a
    // modified click or a status-bar host quirk), detach the temporary menu
    // shortly afterwards instead of leaving `NSStatusItem.menu` bound forever.
    let status_item_for_timeout = status_item.clone();
    let timeout_block = RcBlock::new(
        move |_timer: std::ptr::NonNull<objc2_foundation::NSTimer>| {
            if MACOS_TRAY_MENU_OPEN.with(|open| open.get())
                && !MACOS_TRAY_MENU_TRACKING.with(|tracking| tracking.get())
            {
                detach_macos_tray_menu(&status_item_for_timeout);
            }
            MACOS_TRAY_MENU_TIMER.with(|slot| {
                slot.borrow_mut().take();
            });
        },
    );
    let timer = unsafe {
        objc2_foundation::NSTimer::scheduledTimerWithTimeInterval_repeats_block(
            0.5,
            false,
            &timeout_block,
        )
    };
    MACOS_TRAY_MENU_TIMER.with(|slot| {
        if let Some(previous) = slot.borrow_mut().replace(timer) {
            previous.invalidate();
        }
    });

    MACOS_TRAY_MENU_TRACKING.with(|tracking| tracking.set(false));
    MACOS_TRAY_MENU_OPEN.with(|open| open.set(true));
    status_item.setMenu(Some(&menu));
}

/// Intercept status item clicks with a local event monitor. The native menu is
/// not bound to `NSStatusItem.menu` permanently, so these clicks stay on the
/// app's normal event-dispatch path (a permanent menu routes them through the
/// system menu-bar host and the local monitor never sees them).
#[cfg(target_os = "macos")]
fn install_macos_tray_click_monitor(
    app: &AppHandle,
    tray: &tauri::tray::TrayIcon<Wry>,
) -> tauri::Result<()> {
    let app_handle = app.clone();
    let result = tray.with_inner_tray_icon(move |inner| -> Result<(), String> {
        use objc2_app_kit::{NSEvent, NSEventMask, NSEventType, NSStatusBarButton};
        use objc2_foundation::MainThreadMarker;
        use std::cell::Cell;
        use std::ptr::NonNull;

        let mtm = MainThreadMarker::new().ok_or_else(|| {
            "install_macos_tray_click_monitor must run on the main thread".to_string()
        })?;
        let status_item = inner
            .ns_status_item()
            .ok_or_else(|| "tray icon has no NSStatusItem".to_string())?;
        let button: objc2::rc::Retained<NSStatusBarButton> = status_item
            .button(mtm)
            .ok_or_else(|| "tray icon has no NSStatusBarButton".to_string())?;
        let status_item_for_events = status_item.clone();

        // Track when the tray MouseDown was swallowed so an orphaned press
        // (e.g. focus was stolen mid-click and its MouseUp never reached this
        // monitor) cannot make a much later stray MouseUp show the app.
        const CLICK_STALE_AFTER: Duration = Duration::from_secs(10);
        let left_click_pressed: Cell<Option<Instant>> = Cell::new(None);
        let event_app = app_handle.clone();
        let block: MacosTrayClickMonitorBlock =
            block2::RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
                let event_ref = unsafe { event.as_ref() };
                match event_ref.r#type() {
                    NSEventType::LeftMouseDown => {
                        if !is_tray_status_bar_event(event_ref, &button) {
                            left_click_pressed.set(None);
                            return event.as_ptr();
                        }
                        let main_window_visible =
                            crate::core::window_state::query_main_window_visible(&event_app)
                                .unwrap_or(false);
                        match macos_tray_left_click_action(
                            event_ref.modifierFlags(),
                            main_window_visible,
                        ) {
                            MacosTrayLeftClickAction::ShowMainWindow => {
                                left_click_pressed.set(Some(Instant::now()));
                                std::ptr::null_mut()
                            }
                            MacosTrayLeftClickAction::ShowMenu => {
                                left_click_pressed.set(None);
                                attach_macos_tray_menu_for_click(&status_item_for_events, mtm);
                                event.as_ptr()
                            }
                            MacosTrayLeftClickAction::Ignore => {
                                left_click_pressed.set(None);
                                event.as_ptr()
                            }
                        }
                    }
                    NSEventType::LeftMouseUp => {
                        if let Some(pressed_at) = left_click_pressed.replace(None) {
                            if pressed_at.elapsed() <= CLICK_STALE_AFTER {
                                show_main_window_after_event(&event_app);
                                return std::ptr::null_mut();
                            }
                        }
                        event.as_ptr()
                    }
                    NSEventType::RightMouseDown => {
                        if is_tray_status_bar_event(event_ref, &button) {
                            attach_macos_tray_menu_for_click(&status_item_for_events, mtm);
                        }
                        event.as_ptr()
                    }
                    _ => event.as_ptr(),
                }
            });

        let monitor = unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                NSEventMask::LeftMouseDown | NSEventMask::LeftMouseUp | NSEventMask::RightMouseDown,
                &block,
            )
        }
        .ok_or_else(|| "failed to install macOS tray click monitor".to_string())?;

        MACOS_TRAY_CLICK_MONITOR.with(|slot| {
            *slot.borrow_mut() = Some((block, monitor));
        });
        Ok(())
    })?;
    result.map_err(|msg| tauri::Error::Io(std::io::Error::other(msg)))
}

/// Build and retain the native `NSMenu` used by the tray. It is not bound to
/// `NSStatusItem.menu` permanently (that would route every click through the
/// system menu-bar host and starve the app's click handling);
/// `attach_macos_tray_menu_for_click` binds it only while presenting the context menu.
#[cfg(target_os = "macos")]
fn attach_macos_native_menu(
    tray: &tauri::tray::TrayIcon<Wry>,
    snapshot: TrayMenuSnapshot,
) -> tauri::Result<()> {
    let result = tray.with_inner_tray_icon(move |inner| -> Result<(), String> {
        use objc2_foundation::MainThreadMarker;

        let mtm = MainThreadMarker::new()
            .ok_or_else(|| "attach_macos_native_menu must run on the main thread".to_string())?;
        let status_item = inner
            .ns_status_item()
            .ok_or_else(|| "tray icon has no NSStatusItem".to_string())?;
        let native = build_macos_native_menu(&snapshot)
            .map_err(|err| format!("failed to build macOS tray menu: {err}"))?;

        hide_macos_tray_click_overlay(&status_item, mtm);
        if native.ns_menu_ptr().is_null() {
            return Err("muda::Menu returned a null NSMenu pointer".to_string());
        }
        status_item.setMenu(None);

        MACOS_NATIVE_TRAY_MENU.with(|slot| {
            *slot.borrow_mut() = Some(native);
        });
        Ok(())
    })?;

    result.map_err(|msg| tauri::Error::Io(std::io::Error::other(msg)))
}

/// Update the existing macOS native `NSMenu` items in-place so background status
/// or summary refreshes never close an open tray menu.
#[cfg(target_os = "macos")]
fn update_macos_native_menu(
    app: &AppHandle,
    tray: &tauri::tray::TrayIcon<Wry>,
    snapshot: TrayMenuSnapshot,
) {
    let tray_fallback = tray.clone();
    let _ = app.run_on_main_thread(move || {
        let updated = MACOS_NATIVE_TRAY_MENU.with(|slot| {
            if let Some(native) = slot.borrow().as_ref() {
                native.apply_snapshot(&snapshot);
                true
            } else {
                false
            }
        });
        if !updated {
            if let Err(err) = attach_macos_native_menu(&tray_fallback, snapshot) {
                eprintln!("[vanta] failed to attach macOS native tray menu: {err}");
            }
        }
    });
}

#[cfg(not(target_os = "macos"))]
fn build_tray_menu(
    app: &AppHandle,
    snapshot: &TrayMenuSnapshot,
) -> tauri::Result<(Menu<Wry>, MenuItem<Wry>)> {
    with_language(snapshot.language, || {
        let status_item = MenuItem::with_id(
            app,
            "status_label",
            &snapshot.status_text,
            false,
            None::<&str>,
        )?;
        let summary_item = MenuItem::with_id(
            app,
            "proxy_summary",
            &snapshot.summary_text,
            false,
            None::<&str>,
        )?;
        let traffic_item = MenuItem::with_id(
            app,
            "traffic_speed",
            &snapshot.traffic_text,
            false,
            None::<&str>,
        )?;
        let show_item = MenuItem::with_id(app, "show", &t!("tray.openMain"), true, None::<&str>)?;
        let sep1 = PredefinedMenuItem::separator(app)?;

        let mode_rule = CheckMenuItem::with_id(
            app,
            "mode_rule",
            &t!("tray.modeRule"),
            true,
            snapshot.mode == "rule",
            None::<&str>,
        )?;
        let mode_global = CheckMenuItem::with_id(
            app,
            "mode_global",
            &t!("tray.modeGlobal"),
            true,
            snapshot.mode == "global",
            None::<&str>,
        )?;
        let mode_direct = CheckMenuItem::with_id(
            app,
            "mode_direct",
            &t!("tray.modeDirect"),
            true,
            snapshot.mode == "direct",
            None::<&str>,
        )?;

        let sep2 = PredefinedMenuItem::separator(app)?;
        let toggle_system_proxy = CheckMenuItem::with_id(
            app,
            "toggle_system_proxy",
            &t!("tray.systemProxy"),
            true,
            snapshot.system_proxy,
            None::<&str>,
        )?;
        let toggle_tun = CheckMenuItem::with_id(
            app,
            "toggle_tun",
            &t!("common.tunInterface"),
            true,
            snapshot.tun,
            None::<&str>,
        )?;
        let test_delay = MenuItem::with_id(
            app,
            "test_delay",
            &t!("tray.testDelay"),
            snapshot.running,
            None::<&str>,
        )?;
        let refresh_subscription = MenuItem::with_id(
            app,
            "refresh_subscription",
            &t!("tray.refreshSubscription"),
            true,
            None::<&str>,
        )?;

        let sep3 = PredefinedMenuItem::separator(app)?;
        let copy_env = MenuItem::with_id(
            app,
            "copy_proxy_env",
            &t!("tray.copyProxyEnv"),
            true,
            None::<&str>,
        )?;
        let restart_core = MenuItem::with_id(
            app,
            "restart_core",
            &t!("tray.restartCore"),
            true,
            None::<&str>,
        )?;

        let sep4 = PredefinedMenuItem::separator(app)?;
        let quit_item = MenuItem::with_id(app, "quit", &t!("tray.quit"), true, None::<&str>)?;

        let menu = Menu::with_items(
            app,
            &[
                &status_item,
                &summary_item,
                &traffic_item,
                &show_item,
                &sep1,
                &mode_rule,
                &mode_global,
                &mode_direct,
                &sep2,
                &toggle_system_proxy,
                &toggle_tun,
                &test_delay,
                &refresh_subscription,
                &sep3,
                &copy_env,
                &restart_core,
                &sep4,
                &quit_item,
            ],
        )?;
        Ok((menu, traffic_item))
    })
}

fn format_tooltip(status: &RuntimeStatus, language: Language) -> String {
    with_language(language, || {
        let mut parts = vec![
            "Vanta".to_string(),
            if status.core_running {
                status.observed_mode.to_uppercase()
            } else {
                t!("tray.tooltipStopped")
            },
        ];
        if status.system_proxy {
            parts.push(t!("tray.systemProxy"));
        }
        if status.tun_enabled {
            parts.push("TUN".to_string());
        }
        parts.join(" · ")
    })
}

/// AppKit auto-assigns `Item-0` when an app creates a single `NSStatusItem`
/// without a custom `autosaveName` (which is what `tray-icon` does).
#[cfg(target_os = "macos")]
const MACOS_STATUS_ITEM_PREFERRED_POSITION_KEY: &str = "NSStatusItem Preferred Position Item-0";

/// Positive distance (in points) from the right edge of the menu bar.
/// Using `1.0` instead of `0.0` avoids being treated as unset by any `> 0`
/// check while still sorting to the rightmost third-party menu bar slot.
#[cfg(target_os = "macos")]
const MACOS_STATUS_ITEM_RIGHTMOST_POSITION: f64 = 1.0;

/// Hints macOS WindowServer to place the app's status item at the rightmost
/// edge of the third-party menu bar area on first launch (smaller values sort
/// closer to the right). Existing user preferences (e.g. from ⌘-drag) are kept.
#[cfg(target_os = "macos")]
fn ensure_default_macos_tray_position(key_name: &str) {
    use objc2::rc::autoreleasepool;
    use objc2_foundation::{NSString, NSUserDefaults};

    autoreleasepool(|_| {
        let defaults = NSUserDefaults::standardUserDefaults();
        let key = NSString::from_str(key_name);
        if defaults.objectForKey(&key).is_none() {
            defaults.setDouble_forKey(MACOS_STATUS_ITEM_RIGHTMOST_POSITION, &key);
        }
    });
}

pub fn setup_tray(
    app: &AppHandle,
    language_preference: &str,
    tray_speed_enabled: bool,
) -> tauri::Result<()> {
    let language = Language::resolve(language_preference);
    i18n::set_language(language);
    app.manage(TrayLanguageState(Mutex::new(language)));
    app.manage(TrayViewState(Mutex::new(TrayViewData {
        tray_speed_enabled,
        ..TrayViewData::default()
    })));
    let initial_traffic = TrayTrafficData::default();
    let initial_snapshot = TrayMenuSnapshot::from_state(
        None,
        language,
        &TrayProxySummary::default(),
        &initial_traffic,
    );

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        // Only Linux AppIndicator cannot distinguish left/right clicks; macOS
        // and Windows handle left clicks themselves so they always focus the
        // main window while right clicks keep opening the tray menu.
        .show_menu_on_left_click(cfg!(target_os = "linux"))
        .tooltip("Vanta")
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main_window_after_event(app),
            "mode_rule" => spawn_mode_action(app, "rule"),
            "mode_global" => spawn_mode_action(app, "global"),
            "mode_direct" => spawn_mode_action(app, "direct"),
            "toggle_system_proxy" => spawn_toggle_system_proxy(app),
            "toggle_tun" => spawn_toggle_tun(app),
            "test_delay" => spawn_delay_test(app),
            "refresh_subscription" => spawn_refresh_subscription(app),
            "copy_proxy_env" => {
                copy_proxy_env_to_clipboard(app);
            }
            "restart_core" => spawn_restart_core(app),
            "quit" => {
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            // Reached on Windows with `show_menu_on_left_click` off. macOS uses
            // a native local click monitor instead, and Linux keeps the menu.
            #[cfg(not(target_os = "macos"))]
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
            #[cfg(target_os = "macos")]
            let _ = (tray, event);
        });

    #[cfg(not(target_os = "macos"))]
    {
        let (menu, traffic_item) = build_tray_menu(app, &initial_snapshot)?;
        if let Some(state) = app.try_state::<TrayViewState>() {
            let mut data = state
                .0
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            data.speed_item = Some(traffic_item);
        }
        builder = builder.menu(&menu);
    }

    // On macOS the menu bar item shows the template tray icon and, when
    // enabled, the live upload/download rate title. Other platforms keep
    // their square tray icon and show the rate row inside the native menu.
    #[cfg(target_os = "macos")]
    {
        ensure_default_macos_tray_position(MACOS_STATUS_ITEM_PREFERRED_POSITION_KEY);
        let tray_icon = Image::from_bytes(include_bytes!("../../icons/tray-icon.png"))?;
        // `icon_as_template` is deprecated in favor of a newer builder API that
        // this tauri release does not expose yet.
        #[allow(deprecated)]
        {
            builder = builder.icon(tray_icon).icon_as_template(true);
        }
        if tray_speed_enabled {
            builder = builder.title(format_tray_title(0, 0));
        }
    }
    #[cfg(not(target_os = "macos"))]
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    let tray = builder.build(app)?;
    #[cfg(target_os = "macos")]
    {
        attach_macos_native_menu(&tray, initial_snapshot)?;
        if let Err(err) = install_macos_tray_click_monitor(app, &tray) {
            eprintln!("[vanta] failed to install macOS tray click monitor: {err}");
        }
        // `applied_title` deliberately stays `None` so the first traffic frame
        // re-applies the title and records it only once it was accepted.
        let _ = configure_macos_tray_layout(&tray, tray_speed_enabled);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = tray;
    Ok(())
}

fn apply_tray_menu_snapshot(
    app: &AppHandle,
    tray: &tauri::tray::TrayIcon<Wry>,
    snapshot: TrayMenuSnapshot,
) {
    #[cfg(target_os = "macos")]
    update_macos_native_menu(app, tray, snapshot);

    #[cfg(not(target_os = "macos"))]
    if let Ok((menu, traffic_item)) = build_tray_menu(app, &snapshot) {
        let _ = tray.set_menu(Some(menu));
        if let Some(state) = app.try_state::<TrayViewState>() {
            let mut data = state
                .0
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            data.speed_item = Some(traffic_item);
        }
    }
}

pub fn sync_tray_menu(app: &AppHandle, status: &RuntimeStatus) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    let language = current_language(app);
    let (summary, traffic) = match app.try_state::<TrayViewState>() {
        Some(state) => {
            let mut data = state
                .0
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            data.status = Some(status.clone());
            (data.summary.clone(), data.traffic.clone())
        }
        None => (TrayProxySummary::default(), TrayTrafficData::default()),
    };
    let snapshot = TrayMenuSnapshot::from_state(Some(status), language, &summary, &traffic);
    apply_tray_menu_snapshot(app, &tray, snapshot);
    let _ = tray.set_tooltip(Some(format_tooltip(status, language)));
}

/// Update the selected node/latency row without waiting for a runtime-status
/// change (selecting a node or latency tests do not restart the core).
pub fn set_tray_summary(app: &AppHandle, node_name: Option<String>, delay_ms: Option<u32>) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    let Some(state) = app.try_state::<TrayViewState>() else {
        return;
    };
    let (status, summary, traffic) = {
        let mut data = state
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let next = TrayProxySummary {
            node_name: node_name
                .map(|name| name.trim().to_string())
                .filter(|name| !name.is_empty()),
            delay_ms,
        };
        if data.summary == next {
            return;
        }
        data.summary = next;
        (
            data.status.clone(),
            data.summary.clone(),
            data.traffic.clone(),
        )
    };
    let language = current_language(app);
    let snapshot = TrayMenuSnapshot::from_state(status.as_ref(), language, &summary, &traffic);
    apply_tray_menu_snapshot(app, &tray, snapshot);
}

/// Configures the macOS status item so the live rate title never changes the
/// item's total width:
/// - the button font switches to a fully monospaced font, so digits, spaces
///   and unit letters all share the same advance width; every title produced
///   by `format_tray_title` has the same character count, so the rendered
///   title width stays constant even as padding spaces turn into digits;
/// - when the live rate title is enabled, the status item's `length` is pinned
///   to the widest title the fixed format can ever produce, so the neighbouring
///   menu bar items cannot shift either.
#[cfg(target_os = "macos")]
fn configure_macos_tray_layout(tray: &tauri::tray::TrayIcon<Wry>, speed_enabled: bool) -> bool {
    /// A little breathing room so the pinned width never clips the text.
    const WIDTH_PADDING: f64 = 4.0;
    const MIB: u64 = 1024 * 1024;

    let result = tray.with_inner_tray_icon(move |inner| -> Result<(), String> {
        use objc2_app_kit::{NSFont, NSFontWeightRegular, NSVariableStatusItemLength};
        use objc2_foundation::{MainThreadMarker, NSSize, NSString};

        let mtm = MainThreadMarker::new()
            .ok_or_else(|| "configure_macos_tray_layout must run on the main thread".to_string())?;
        let status_item = inner
            .ns_status_item()
            .ok_or_else(|| "tray icon has no NSStatusItem".to_string())?;
        let button = status_item
            .button(mtm)
            .ok_or_else(|| "tray icon has no NSStatusBarButton".to_string())?;
        let point_size = button
            .font()
            .map(|font| font.pointSize())
            .filter(|size| *size > 0.0)
            .unwrap_or(13.0);
        let font =
            NSFont::monospacedSystemFontOfSize_weight(point_size, unsafe { NSFontWeightRegular });
        button.setFont(Some(&font));

        if !speed_enabled {
            // Icon-only item: let AppKit size it from its contents again.
            status_item.setLength(NSVariableStatusItemLength);
            return Ok(());
        }

        // Probe the real formatter for each numeric shape (1.00 / 10.0 / 995)
        // at the widest unit, so the probes stay in sync if the title format
        // changes. `sizeThatFits` measures the whole button (icon, spacing and
        // title); the title is restored within the same main-thread turn, so
        // AppKit never draws a probe.
        let original_title = button.title();
        let mut widest: f64 = 0.0;
        for bytes in [MIB, 10 * MIB, 995 * MIB] {
            let probe = format_tray_title(bytes, bytes);
            button.setTitle(&NSString::from_str(&probe));
            let size = button.sizeThatFits(NSSize::new(f64::INFINITY, f64::INFINITY));
            widest = widest.max(size.width);
        }
        button.setTitle(&original_title);
        if widest > 0.0 {
            status_item.setLength(widest + WIDTH_PADDING);
        } else {
            status_item.setLength(NSVariableStatusItemLength);
        }
        Ok(())
    });
    match result {
        Ok(Ok(())) => true,
        Ok(Err(err)) => {
            eprintln!("[vanta] failed to configure macOS tray title layout: {err}");
            false
        }
        Err(err) => {
            eprintln!("[vanta] failed to access macOS tray icon: {err}");
            false
        }
    }
}

/// Forget the last applied title so the next traffic frame retries it.
#[cfg(target_os = "macos")]
fn reset_applied_tray_title(app: &AppHandle) {
    if let Some(state) = app.try_state::<TrayViewState>() {
        state
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .applied_title = None;
    }
}

fn refresh_tray_traffic_item(app: &AppHandle, rate: Option<(u64, u64)>) {
    let Some(state) = app.try_state::<TrayViewState>() else {
        return;
    };
    // Only the parts that actually changed relative to the last applied
    // snapshot are forwarded to AppKit, so idle traffic or unchanged rounding
    // never triggers a status bar relayout.
    let (speed_update, title_update) = {
        let mut data = state
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match rate {
            Some((upload, download)) => {
                data.traffic.upload = upload;
                data.traffic.download = download;
            }
            None => {
                if data.traffic.upload == 0 && data.traffic.download == 0 {
                    return;
                }
                data.traffic = TrayTrafficData::default();
            }
        }
        let speed_text = format_traffic_rates(data.traffic.upload, data.traffic.download);
        let speed_update = take_speed_text_change(&mut data.applied_speed_text, speed_text);
        #[cfg(target_os = "macos")]
        let title_update = {
            let title = data
                .tray_speed_enabled
                .then(|| format_tray_title(data.traffic.upload, data.traffic.download));
            take_title_change(&mut data.applied_title, title)
        };
        #[cfg(not(target_os = "macos"))]
        let title_update: Option<Option<String>> = None;
        (speed_update, title_update)
    };
    if speed_update.is_none() && title_update.is_none() {
        return;
    }

    #[cfg(target_os = "macos")]
    {
        // Tray title and menu item live on AppKit's main thread; update both
        // together so rates stay consistent across the menu bar and dropdown.
        let Some(tray) = app.tray_by_id(TRAY_ID) else {
            return;
        };
        let app_handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            if let Some(title) = title_update {
                // Font and item length stay configured across title changes;
                // only the text itself needs updating here.
                if tray.set_title(title.as_deref()).is_err() {
                    reset_applied_tray_title(&app_handle);
                }
            }
            if let Some(text) = speed_update {
                MACOS_NATIVE_TRAY_MENU.with(|slot| {
                    if let Some(native) = slot.borrow().as_ref() {
                        native.speed_item.set_text(&text);
                    }
                });
            }
        });
    }
    #[cfg(not(target_os = "macos"))]
    if let Some(text) = speed_update {
        let speed_item = state
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .speed_item
            .clone();
        if let Some(item) = speed_item {
            let _ = item.set_text(&text);
        }
    }
}

/// Show or hide the live upload/download rates in the tray/menu bar icon.
/// The rate row inside the tray dropdown menu remains visible in both states.
pub fn set_tray_speed_enabled(app: &AppHandle, enabled: bool) {
    let Some(state) = app.try_state::<TrayViewState>() else {
        return;
    };
    let mut data = state
        .0
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if data.tray_speed_enabled == enabled {
        return;
    }
    data.tray_speed_enabled = enabled;
    #[cfg(target_os = "macos")]
    let title = {
        let title = enabled.then(|| format_tray_title(data.traffic.upload, data.traffic.download));
        data.applied_title = title.clone();
        title
    };
    drop(data);

    #[cfg(target_os = "macos")]
    {
        let Some(tray) = app.tray_by_id(TRAY_ID) else {
            return;
        };
        let app_handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            let title_ok = tray.set_title(title.as_deref()).is_ok();
            let layout_ok = configure_macos_tray_layout(&tray, enabled);
            if !title_ok || !layout_ok {
                reset_applied_tray_title(&app_handle);
            }
        });
    }
}

/// Feed a real-time rate sample into the tray speed row.
pub fn record_tray_traffic(app: &AppHandle, upload: u64, download: u64) {
    refresh_tray_traffic_item(app, Some((upload, download)));
}

/// Clear the tray speed row when the active core session ends.
pub fn reset_tray_traffic(app: &AppHandle) {
    refresh_tray_traffic_item(app, None);
}

/// Applies a language preference from UiState and rebuilds the tray immediately
/// when the resolved language changed.
pub async fn update_tray_language(app: &AppHandle, language_preference: &str) {
    let language = Language::resolve(language_preference);
    i18n::set_language(language);
    let changed = match app.try_state::<TrayLanguageState>() {
        Some(state) => {
            let mut current = state
                .0
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let changed = *current != language;
            *current = language;
            changed
        }
        None => false,
    };
    if !changed {
        return;
    }
    if let Some(core) = app.try_state::<Arc<CoreManager>>() {
        let status = core.status().await;
        sync_tray_menu(app, &status);
    }
}

fn core_state(app: &AppHandle) -> Option<Arc<CoreManager>> {
    app.try_state::<Arc<CoreManager>>()
        .map(|state| state.inner().clone())
}

fn report_tray_error(app: &AppHandle, err: String) {
    eprintln!("[vanta] tray action failed: {err}");
    let _ = app.emit("tray-error", err);
}

fn spawn_tray_task<F, Fut>(app: &AppHandle, task: F)
where
    F: FnOnce(AppHandle, Arc<CoreManager>) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Result<(), String>> + Send + 'static,
{
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let Some(core) = core_state(&app) else {
            return;
        };
        if let Err(err) = task(app.clone(), core).await {
            report_tray_error(&app, err);
        }
    });
}

fn spawn_mode_action(app: &AppHandle, mode: &'static str) {
    spawn_tray_task(app, move |app, core| async move {
        commands::set_proxy_mode_inner(&app, &core, mode)
            .await
            .map(|_| ())
    });
}

fn spawn_toggle_system_proxy(app: &AppHandle) {
    spawn_tray_task(app, |app, core| async move {
        let status = core.status().await;
        let enabled = !status.system_proxy;
        commands::set_system_proxy_inner(&app, &core, enabled)
            .await
            .map(|_| ())
    });
}

fn spawn_toggle_tun(app: &AppHandle) {
    spawn_tray_task(app, |app, core| async move {
        let status = core.status().await;
        let enabled = !status.tun_enabled;
        // `set_tun_enabled_inner` ensures the privileged service is installed,
        // running, and running the current core before TUN starts.
        commands::set_tun_enabled_inner(&app, &core, enabled)
            .await
            .map(|_| ())
    });
}

fn spawn_restart_core(app: &AppHandle) {
    spawn_tray_task(app, |app, core| async move {
        core.start(&app).await.map(|_| ())
    });
}

fn spawn_refresh_subscription(app: &AppHandle) {
    spawn_tray_task(app, |app, core| async move {
        let _state = core.state_lock.lock().await;
        let composition = { core.settings.lock().await.composition.clone() };
        if composition.is_empty() {
            return Err(t!("tray.noActiveProfile"));
        }
        let profiles = profile_store::load_profiles(&core.paths);
        let remote_ids: Vec<(String, String)> = composition
            .sources
            .iter()
            .filter_map(|source| {
                profiles
                    .iter()
                    .find(|p| p.id == source.profile_id && p.profile_type == "remote")
                    .map(|p| (p.id.clone(), p.name.clone()))
            })
            .collect();
        if remote_ids.is_empty() {
            return Err(t!("tray.allLocalProfiles"));
        }
        let mut refreshed_any = false;
        let mut last_err: Option<String> = None;
        for (id, name) in &remote_ids {
            match core
                .refresh_remote_profile_validated(&app, id, name, Some(&composition))
                .await
            {
                Ok(_) => refreshed_any = true,
                Err(err) => last_err = Some(err),
            }
        }
        if refreshed_any {
            let _ = app.emit("profiles-updated", ());
            core.reload_or_start(&app).await?;
        }
        if let Some(err) = last_err {
            if !refreshed_any {
                return Err(err);
            }
        }
        Ok(())
    });
}

fn spawn_delay_test(app: &AppHandle) {
    spawn_tray_task(app, |app, core| async move {
        test_tray_node_delay(&app, &core).await
    });
}

async fn test_tray_node_delay(app: &AppHandle, core: &Arc<CoreManager>) -> Result<(), String> {
    let status = core.status().await;
    if !status.core_running {
        return Err(t!("tray.coreNotRunning"));
    }
    let addr = status.controller_addr.clone();
    let secret = status.controller_secret.clone();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|e| t!("core.profile.createHttpClientFailed", e = e))?;

    let summary_node = app.try_state::<TrayViewState>().and_then(|state| {
        state
            .0
            .lock()
            .ok()
            .map(|data| data.summary.node_name.clone())
    });
    let node = match summary_node.flatten() {
        Some(node) => node,
        None => {
            let response = client
                .get(format!("http://{addr}/proxies"))
                .bearer_auth(&secret)
                .send()
                .await
                .map_err(|e| t!("tray.readProxiesFailed", e = e))?;
            let payload: serde_json::Value = response
                .json()
                .await
                .map_err(|e| t!("tray.parseProxiesFailed", e = e))?;
            payload
                .get("proxies")
                .and_then(|value| value.as_object())
                .and_then(|map| {
                    map.values().find_map(|item| {
                        item.get("now")
                            .and_then(|now| now.as_str())
                            .map(str::to_string)
                    })
                })
                .ok_or_else(|| t!("tray.selectedNodeMissing"))?
        }
    };

    let encoded: String = url::form_urlencoded::byte_serialize(node.as_bytes()).collect();
    let response = client
        .get(format!(
            "http://{addr}/proxies/{encoded}/delay?url=https%3A%2F%2Fwww.gstatic.com%2Fgenerate_204&timeout=5000"
        ))
        .bearer_auth(&secret)
        .send()
        .await
        .map_err(|e| t!("tray.delayTestRequestFailed", e = e))?;
    let delay = if response.status().is_success() {
        response
            .json::<serde_json::Value>()
            .await
            .ok()
            .and_then(|value| value.get("delay").and_then(|d| d.as_u64()))
            .map(|d| d as u32)
            .unwrap_or(0)
    } else {
        0
    };
    set_tray_summary(app, Some(node), Some(delay));
    Ok(())
}

/// Write text to the system clipboard. Returns false when no clipboard tool is available.
fn write_clipboard(text: &str) -> bool {
    #[cfg(target_os = "macos")]
    let candidates: &[(&str, &[&str])] = &[("pbcopy", &[])];
    #[cfg(target_os = "windows")]
    let candidates: &[(&str, &[&str])] = &[("clip", &[])];
    #[cfg(target_os = "linux")]
    let candidates: &[(&str, &[&str])] = &[
        ("wl-copy", &[]),
        ("xclip", &["-selection", "clipboard"]),
        ("xsel", &["--clipboard", "--input"]),
    ];
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    let candidates: &[(&str, &[&str])] = &[];

    for (program, args) in candidates {
        let mut command = Command::new(program);
        command.args(*args).stdin(Stdio::piped());
        // Avoid flashing a console window when spawning `clip` from a GUI app.
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let Ok(mut child) = command.spawn() else {
            continue;
        };
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text.as_bytes());
        }
        if child.wait().map(|status| status.success()).unwrap_or(false) {
            return true;
        }
    }
    false
}

fn copy_proxy_env_to_clipboard(app: &AppHandle) {
    let port = app
        .try_state::<Arc<CoreManager>>()
        .and_then(|core| core.settings.try_lock().ok().map(|s| s.mixed_port))
        .unwrap_or(7897);

    let snippet = format!(
        "export https_proxy=http://127.0.0.1:{port} http_proxy=http://127.0.0.1:{port} all_proxy=socks5://127.0.0.1:{port}"
    );
    if write_clipboard(&snippet) {
        let _ = app.emit("tray-action", "copied:env");
    }
}

#[cfg(target_os = "macos")]
const MACOS_WORKSPACE_OPEN_STALE_AFTER: Duration = Duration::from_secs(2);
#[cfg(target_os = "macos")]
const MACOS_WORKSPACE_OPEN_COOLDOWN: Duration = Duration::from_secs(1);

/// Rate-limits LaunchServices workspace-open requests. Tracks a request id so a
/// late completion from an expired/abandoned request cannot clear a newer one,
/// and expires a stuck in-flight request so workspace activation never stays
/// permanently disabled.
#[cfg(target_os = "macos")]
#[derive(Default)]
struct MacosWorkspaceOpenGate {
    next_request_id: u64,
    in_flight: Option<(u64, Instant)>,
    last_attempt: Option<Instant>,
}

#[cfg(target_os = "macos")]
impl MacosWorkspaceOpenGate {
    fn try_begin(&mut self, now: Instant) -> Option<u64> {
        if self.in_flight.is_some_and(|(_, started)| {
            now.saturating_duration_since(started) < MACOS_WORKSPACE_OPEN_STALE_AFTER
        }) {
            return None;
        }
        if self
            .last_attempt
            .is_some_and(|last| now.saturating_duration_since(last) < MACOS_WORKSPACE_OPEN_COOLDOWN)
        {
            return None;
        }
        self.next_request_id = self.next_request_id.wrapping_add(1);
        let request_id = self.next_request_id;
        self.in_flight = Some((request_id, now));
        self.last_attempt = Some(now);
        Some(request_id)
    }

    fn finish(&mut self, request_id: u64) {
        if matches!(self.in_flight, Some((id, _)) if id == request_id) {
            self.in_flight = None;
        }
    }
}

#[cfg(target_os = "macos")]
static MACOS_WORKSPACE_OPEN_GATE: std::sync::Mutex<MacosWorkspaceOpenGate> =
    std::sync::Mutex::new(MacosWorkspaceOpenGate {
        next_request_id: 0,
        in_flight: None,
        last_attempt: None,
    });

/// Apply a macOS activation policy immediately when called on the main thread,
/// falling back to Tauri's queued dispatch otherwise. Applying it synchronously
/// during startup ensures the first visible window is created under `Regular`
/// instead of being briefly ordered as an Accessory window over fullscreen apps.
#[cfg(target_os = "macos")]
fn apply_macos_activation_policy(app: &AppHandle, policy: tauri::ActivationPolicy) {
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
    use objc2_foundation::MainThreadMarker;

    let Some(mtm) = MainThreadMarker::new() else {
        let _ = app.set_activation_policy(policy);
        return;
    };
    let ns_policy = match policy {
        tauri::ActivationPolicy::Regular => NSApplicationActivationPolicy::Regular,
        tauri::ActivationPolicy::Accessory => NSApplicationActivationPolicy::Accessory,
        _ => NSApplicationActivationPolicy::Prohibited,
    };
    let ns_app = NSApplication::sharedApplication(mtm);
    if ns_app.activationPolicy() != ns_policy {
        let _ = ns_app.setActivationPolicy(ns_policy);
    }
    if ns_policy == NSApplicationActivationPolicy::Regular {
        ns_app.unhide(None);
    }
}

/// Return the current `.app` bundle URL when running from a macOS application
/// bundle (`None` for unbundled dev binaries like `target/debug/vanta`).
#[cfg(target_os = "macos")]
fn current_macos_app_bundle_url() -> Option<objc2::rc::Retained<objc2_foundation::NSURL>> {
    use objc2_foundation::NSBundle;

    let bundle_url = NSBundle::mainBundle().bundleURL();
    if !bundle_url.isFileURL() {
        return None;
    }
    let ext = bundle_url.pathExtension().map(|s| s.to_string());
    is_macos_app_bundle_extension(ext.as_deref()).then_some(bundle_url)
}

/// Snapshot of the macOS window/activation state captured *before* the app
/// switches back to `Regular` and orders the main window, so the focus path
/// can decide whether a LaunchServices Space switch is required. Capturing it
/// before `enter_main_window_mode` matters because that call activates the
/// policy change and `unhide`s the app, which would otherwise skew
/// `was_active` / `came_from_accessory`.
#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Default)]
struct MacosMainWindowFocusState {
    was_active: bool,
    on_active_space: bool,
    came_from_accessory: bool,
}

#[cfg(target_os = "macos")]
fn capture_macos_main_window_focus_state(app: &AppHandle) -> MacosMainWindowFocusState {
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSWindow};
    use objc2_foundation::MainThreadMarker;

    let Some(mtm) = MainThreadMarker::new() else {
        return MacosMainWindowFocusState::default();
    };
    let ns_app = NSApplication::sharedApplication(mtm);
    let on_active_space = app
        .get_webview_window("main")
        .and_then(|window| window.ns_window().ok())
        .and_then(|ptr| unsafe { ptr.cast::<NSWindow>().as_ref() })
        .is_some_and(|window| window.isOnActiveSpace());
    MacosMainWindowFocusState {
        was_active: ns_app.isActive(),
        on_active_space,
        came_from_accessory: ns_app.activationPolicy() == NSApplicationActivationPolicy::Accessory,
    }
}

/// Decide whether showing the main window needs a LaunchServices workspace
/// open to switch out of another app's fullscreen Space. Coming from
/// `Accessory` mode always counts: the window has no Space assignment yet, and
/// `isOnActiveSpace()` / `isActive()` are unreliable for it.
#[cfg(target_os = "macos")]
fn macos_needs_workspace_open(state: MacosMainWindowFocusState) -> bool {
    state.came_from_accessory || !state.was_active || !state.on_active_space
}

/// Run `task` on the main thread after the current event finishes dispatching.
#[cfg(target_os = "macos")]
fn defer_on_main_thread<F>(app: &AppHandle, task: F)
where
    F: FnOnce(&AppHandle) + Send + 'static,
{
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || task(&handle));
    });
}

/// Run a follow-up focus pass on the main thread with workspace-open requests
/// disabled, so a delayed pass can never feed back into another `Reopen`.
#[cfg(target_os = "macos")]
fn spawn_main_window_follow_up(app: &AppHandle) {
    defer_on_main_thread(app, |app| show_main_window_inner(app, false));
}

/// Ask LaunchServices to foreground the current `.app` bundle, matching the
/// Dock-click / `open -a` path that reliably switches out of another app's
/// fullscreen Space back to the Space owning Vanta's open main window.
/// Returns `true` when a LaunchServices workspace-open request was issued (or
/// a follow-up focus pass was scheduled for unbundled dev binaries), and
/// `false` when the gate suppressed it so the caller can fall back to ordering
/// the window front directly.
#[cfg(target_os = "macos")]
fn request_macos_workspace_open(app: &AppHandle) -> bool {
    use objc2_app_kit::{NSRunningApplication, NSWorkspace, NSWorkspaceOpenConfiguration};
    use objc2_foundation::NSError;

    let Some(bundle_url) = current_macos_app_bundle_url() else {
        // Unbundled dev binaries cannot be opened via LaunchServices; schedule
        // a post-event main-thread follow-up focus pass instead.
        spawn_main_window_follow_up(app);
        return true;
    };
    let request_id = {
        let mut gate = MACOS_WORKSPACE_OPEN_GATE
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        match gate.try_begin(Instant::now()) {
            Some(id) => id,
            None => return false,
        }
    };

    let config = NSWorkspaceOpenConfiguration::configuration();
    config.setActivates(true);
    config.setAddsToRecentItems(false);

    let app_for_completion = app.clone();
    let completion = block2::RcBlock::new(
        move |_running: *mut NSRunningApplication, _err: *mut NSError| {
            {
                let mut gate = MACOS_WORKSPACE_OPEN_GATE
                    .lock()
                    .unwrap_or_else(|err| err.into_inner());
                gate.finish(request_id);
            }
            let handle = app_for_completion.clone();
            let _ = app_for_completion
                .run_on_main_thread(move || show_main_window_inner(&handle, false));
        },
    );

    NSWorkspace::sharedWorkspace().openApplicationAtURL_configuration_completionHandler(
        &bundle_url,
        &config,
        Some(&completion),
    );
    true
}

/// Bring the main window to the front across Spaces and fullscreen apps.
///
/// When the main window is already visible on a desktop Space and the user is
/// inside another app's fullscreen Space, in-process window ordering
/// (`makeKeyAndOrderFront:` / `orderFrontRegardless`) only reorders within the
/// desktop Space, and macOS 14+ cooperative `NSApp.activate()` can be ignored
/// while the fullscreen app owns focus. Combine direct AppKit activation with a
/// LaunchServices `NSWorkspace.openApplicationAtURL` request (the same system
/// path as clicking the Dock icon) whenever Vanta is inactive, its window is
/// not on the active Space, or it is returning from `Accessory` mode.
///
/// When a Space switch is required, the LaunchServices request is issued
/// *before* the window is shown/ordered: the request switches to the desktop
/// Space, then its completion handler (and the resulting `Reopen` event)
/// re-enters `show_main_window_inner` with `allow_workspace_open = false` and
/// shows the window on the now-active Space.
///
/// `orderFrontRegardless()` is only called once the window reports
/// `isOnActiveSpace()`: ordering a window front while it still belongs to
/// another Space (or is unassigned after `Accessory` mode) is what presents it
/// above another app's fullscreen Space instead of switching back.
///
/// Returns `true` when the window was ordered on the active Space, or `false`
/// when a workspace-open request was issued and the follow-up pass will show
/// the window.
#[cfg(target_os = "macos")]
fn focus_macos_main_window(
    app: &AppHandle,
    window: &tauri::WebviewWindow,
    allow_workspace_open: bool,
    state: MacosMainWindowFocusState,
) -> bool {
    use objc2::sel;
    use objc2_app_kit::{
        NSApplication, NSApplicationActivationOptions, NSRunningApplication, NSWindow,
    };
    use objc2_foundation::{MainThreadMarker, NSObjectProtocol};

    let Some(mtm) = MainThreadMarker::new() else {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return true;
    };
    let ns_app = NSApplication::sharedApplication(mtm);
    ns_app.unhide(None);

    if allow_workspace_open
        && macos_needs_workspace_open(state)
        && request_macos_workspace_open(app)
    {
        return false;
    }

    let ns_window = window
        .ns_window()
        .ok()
        .and_then(|ptr| unsafe { ptr.cast::<NSWindow>().as_ref() });

    let _ = window.unminimize();
    let _ = window.show();

    if let Some(ns_window) = ns_window {
        if ns_window.isMiniaturized() {
            ns_window.deminiaturize(None);
        }
    }

    let running = NSRunningApplication::currentApplication();
    if ns_app.respondsToSelector(sel!(activate)) {
        ns_app.activate();
        let _ = running.activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows);
    } else {
        #[allow(deprecated)]
        ns_app.activateIgnoringOtherApps(true);
        #[allow(deprecated)]
        let _ = running.activateWithOptions(
            NSApplicationActivationOptions::ActivateAllWindows
                | NSApplicationActivationOptions::ActivateIgnoringOtherApps,
        );
    }

    if let Some(ns_window) = ns_window {
        ns_window.makeKeyAndOrderFront(None);
        if ns_window.isOnActiveSpace() {
            ns_window.orderFrontRegardless();
        }
    }
    true
}

/// Restore the Regular activation policy when the main window is visible.
/// Accessory (menu-bar agent) windows are not assigned to a Space, so macOS
/// presents them above fullscreen apps; switching back to Regular lets the
/// window participate in normal Space/window management again.
pub fn enter_main_window_mode(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    apply_macos_activation_policy(app, tauri::ActivationPolicy::Regular);
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

/// Switch macOS activation policy to Accessory when the main window hides to the
/// tray so background tray interactions do not pull focus or switch Spaces.
pub fn enter_tray_background_mode(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    apply_macos_activation_policy(app, tauri::ActivationPolicy::Accessory);
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

pub fn show_main_window(app: &AppHandle) {
    show_main_window_inner(app, true);
}

/// Show the main window after the current status-item click or menu-tracking
/// event has finished. Requesting activation/Space switches synchronously from
/// a local `NSEvent` monitor or while a menu is unwinding is ignored by macOS
/// when another app owns the active fullscreen Space.
fn show_main_window_after_event(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    defer_on_main_thread(app, show_main_window);
    #[cfg(not(target_os = "macos"))]
    show_main_window(app);
}

/// Variant for the macOS `Reopen` Apple event (Dock icon click, or a
/// LaunchServices open request already triggered elsewhere). The OS is
/// already activating the app / switching Spaces, so do not issue another
/// LaunchServices workspace-open request that could feed back into `Reopen`.
#[cfg(target_os = "macos")]
pub fn show_main_window_from_reopen(app: &AppHandle) {
    show_main_window_inner(app, false);
}

fn show_main_window_inner(app: &AppHandle, allow_workspace_open: bool) {
    #[cfg(target_os = "macos")]
    let focus_state = capture_macos_main_window_focus_state(app);
    enter_main_window_mode(app);
    let Some(window) = app.get_webview_window("main") else {
        crate::core::window_state::set_main_window_active(false);
        return;
    };
    #[cfg(target_os = "macos")]
    let shown = focus_macos_main_window(app, &window, allow_workspace_open, focus_state);
    #[cfg(not(target_os = "macos"))]
    let shown = {
        let _ = allow_workspace_open;
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        true
    };
    crate::core::window_state::set_main_window_active(shown);
}

#[cfg(test)]
mod tests {
    use super::{
        format_proxy_summary, format_speed, format_speed_fixed, format_status_text,
        format_traffic_rates, format_tray_title, take_speed_text_change, Language,
        TrayMenuSnapshot, TrayProxySummary, TrayTrafficData,
    };
    use crate::core::models::RuntimeStatus;

    #[test]
    fn tray_menu_snapshot_reflects_default_and_active_status() {
        let default_snapshot = TrayMenuSnapshot::from_state(
            None,
            Language::ZhCn,
            &TrayProxySummary::default(),
            &TrayTrafficData::default(),
        );
        assert_eq!(default_snapshot.mode, "rule");
        assert!(!default_snapshot.running);
        assert!(!default_snapshot.system_proxy);
        assert!(!default_snapshot.tun);
        assert_eq!(default_snapshot.status_text, "Vanta · 内核已停止");
        assert_eq!(default_snapshot.summary_text, "未选择节点");
        assert_eq!(default_snapshot.traffic_text, "↓ 0 B/s · ↑ 0 B/s");

        let status = RuntimeStatus {
            core_running: true,
            core_started_at: Some(1_700_000_000_000),
            core_version: "Mihomo v1.19.0".to_string(),
            binary_found: true,
            binary_path: None,
            observed_mode: "global".to_string(),
            desired_mode: "global".to_string(),
            system_proxy: true,
            tun_enabled: true,
            leak_protection_enabled: false,
            service_installed: true,
            service_running: true,
            service_version: None,
            service_compatible: true,
            service_core_outdated: false,
            tun_supported: true,
            mixed_port: 7897,
            controller_addr: "127.0.0.1:9097".to_string(),
            controller_secret: String::new(),
            last_error: None,
            storage_warning: None,
        };
        let summary = TrayProxySummary {
            node_name: Some("Tokyo 01".to_string()),
            delay_ms: Some(38),
        };
        let traffic = TrayTrafficData {
            upload: 2048,
            download: 4096,
        };

        let active_snapshot =
            TrayMenuSnapshot::from_state(Some(&status), Language::EnUs, &summary, &traffic);
        assert_eq!(active_snapshot.mode, "global");
        assert!(active_snapshot.running);
        assert!(active_snapshot.system_proxy);
        assert!(active_snapshot.tun);
        assert_eq!(active_snapshot.status_text, "Vanta · Running (GLOBAL)");
        assert_eq!(active_snapshot.summary_text, "Tokyo 01 · 38 ms");
        assert_eq!(active_snapshot.traffic_text, "↓ 4.0 KB/s · ↑ 2.0 KB/s");
    }

    #[test]
    fn explicit_language_preferences_are_respected() {
        assert_eq!(
            Language::resolve_with_locale("en-US", Some("zh-CN")),
            Language::EnUs
        );
        assert_eq!(
            Language::resolve_with_locale("zh-CN", Some("en-US")),
            Language::ZhCn
        );
    }

    #[test]
    fn system_preference_follows_system_locale() {
        assert_eq!(
            Language::resolve_with_locale("system", Some("en-GB")),
            Language::EnUs
        );
        assert_eq!(
            Language::resolve_with_locale("system", Some("zh-Hans-CN")),
            Language::ZhCn
        );
        assert_eq!(
            Language::resolve_with_locale("system", Some("fr-FR")),
            Language::ZhCn
        );
        assert_eq!(
            Language::resolve_with_locale("system", None),
            Language::ZhCn
        );
    }

    #[test]
    fn status_text_is_localized() {
        assert_eq!(
            format_status_text(Language::ZhCn, true, "rule"),
            "Vanta · 运行中 (RULE)"
        );
        assert_eq!(
            format_status_text(Language::EnUs, true, "rule"),
            "Vanta · Running (RULE)"
        );
        assert_eq!(
            format_status_text(Language::EnUs, false, "rule"),
            "Vanta · Core Stopped"
        );
        assert_eq!(
            format_status_text(Language::ZhCn, false, "rule"),
            "Vanta · 内核已停止"
        );
    }

    #[test]
    fn proxy_summary_shows_selected_node_and_latency_state() {
        let mut summary = TrayProxySummary::default();
        assert_eq!(
            format_proxy_summary(Language::ZhCn, false, &summary),
            "未选择节点"
        );
        assert_eq!(
            format_proxy_summary(Language::ZhCn, true, &summary),
            "暂无活跃流量"
        );
        assert_eq!(
            format_proxy_summary(Language::EnUs, true, &summary),
            "No active traffic"
        );
        summary.node_name = Some("香港 01".to_string());
        assert_eq!(
            format_proxy_summary(Language::ZhCn, true, &summary),
            "香港 01 · 未测速"
        );
        summary.delay_ms = Some(0);
        assert_eq!(
            format_proxy_summary(Language::EnUs, true, &summary),
            "香港 01 · Timed out"
        );
        summary.delay_ms = Some(42);
        assert_eq!(
            format_proxy_summary(Language::ZhCn, true, &summary),
            "香港 01 · 42 ms"
        );
        summary.node_name = Some("DIRECT".to_string());
        summary.delay_ms = None;
        assert_eq!(format_proxy_summary(Language::ZhCn, true, &summary), "直连");
        assert_eq!(
            format_proxy_summary(Language::EnUs, true, &summary),
            "Direct"
        );
    }

    #[test]
    fn speed_rates_use_compact_units() {
        assert_eq!(format_speed(0), "0 B/s");
        assert_eq!(format_speed(512), "512 B/s");
        assert_eq!(format_speed(1024), "1.0 KB/s");
        assert_eq!(format_speed(1024 * 1024), "1.0 MB/s");
        assert_eq!(format_traffic_rates(512, 1024), "↓ 1.0 KB/s · ↑ 512 B/s");
        assert_eq!(format_tray_title(512, 1024), "↓1.00K ↑ 512B");
    }

    #[test]
    fn tray_title_keeps_a_constant_width() {
        assert_eq!(format_speed_fixed(0), "   0B");
        assert_eq!(format_speed_fixed(512), " 512B");
        assert_eq!(format_speed_fixed(1024), "1.00K");
        assert_eq!(format_speed_fixed(12_345), "12.1K");
        assert_eq!(format_speed_fixed(150 * 1024), " 150K");
        assert_eq!(format_speed_fixed(1024 * 1024), "1.00M");
        // Unit rollover boundaries and the sub-10 rounding branch.
        assert_eq!(format_speed_fixed(999), " 999B");
        assert_eq!(format_speed_fixed(1000), "0.98K");
        assert_eq!(format_speed_fixed(9_994), "9.76K");
        assert_eq!(format_speed_fixed(999 * 1024), " 999K");
        assert_eq!(format_speed_fixed(1023 * 1024), "1.00M");
        let expected_len = format_tray_title(0, 0).chars().count();
        assert_eq!(format_tray_title(0, 0), "↓   0B ↑   0B");
        for sample in [
            0u64,
            1,
            512,
            1024,
            12_345,
            999_999,
            1024 * 1024,
            128 * 1024 * 1024,
            3 * 1024 * 1024 * 1024,
            u64::MAX,
        ] {
            let title = format_tray_title(sample, sample);
            assert_eq!(title.chars().count(), expected_len, "{sample} -> {title}");
        }
    }

    #[test]
    fn speed_text_updates_are_deduplicated_until_text_changes() {
        let mut applied = None;
        assert_eq!(
            take_speed_text_change(&mut applied, "↓ 0 B/s · ↑ 0 B/s".to_string()),
            Some("↓ 0 B/s · ↑ 0 B/s".to_string())
        );
        assert_eq!(
            take_speed_text_change(&mut applied, "↓ 0 B/s · ↑ 0 B/s".to_string()),
            None
        );
        assert_eq!(
            take_speed_text_change(&mut applied, "↓ 1.0 KB/s · ↑ 0 B/s".to_string()),
            Some("↓ 1.0 KB/s · ↑ 0 B/s".to_string())
        );
        assert_eq!(
            take_speed_text_change(&mut applied, "↓ 1.0 KB/s · ↑ 0 B/s".to_string()),
            None
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn tray_title_updates_are_deduplicated_until_title_changes() {
        use super::take_title_change;

        let mut applied: Option<String> = None;
        assert_eq!(
            take_title_change(&mut applied, Some("↓1.00K ↑ 512B".to_string())),
            Some(Some("↓1.00K ↑ 512B".to_string()))
        );
        assert_eq!(
            take_title_change(&mut applied, Some("↓1.00K ↑ 512B".to_string())),
            None
        );
        assert_eq!(take_title_change(&mut applied, None), Some(None));
        assert_eq!(take_title_change(&mut applied, None), None);
        assert_eq!(
            take_title_change(&mut applied, Some("↓2.00M ↑ 512B".to_string())),
            Some(Some("↓2.00M ↑ 512B".to_string()))
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_tray_position_defaults_to_rightmost_without_overwriting_user_choice() {
        use objc2::rc::autoreleasepool;
        use objc2_foundation::{NSString, NSUserDefaults};

        struct DefaultsKeyGuard<'a> {
            defaults: &'a NSUserDefaults,
            key: &'a NSString,
        }

        impl Drop for DefaultsKeyGuard<'_> {
            fn drop(&mut self) {
                self.defaults.removeObjectForKey(self.key);
            }
        }

        autoreleasepool(|_| {
            let defaults = NSUserDefaults::standardUserDefaults();
            let test_key = format!(
                "NSStatusItem Preferred Position Test-{}",
                uuid::Uuid::new_v4()
            );
            let ns_key = NSString::from_str(&test_key);
            let _guard = DefaultsKeyGuard {
                defaults: &defaults,
                key: &ns_key,
            };

            super::ensure_default_macos_tray_position(&test_key);
            assert_eq!(
                defaults.doubleForKey(&ns_key),
                super::MACOS_STATUS_ITEM_RIGHTMOST_POSITION
            );

            defaults.setDouble_forKey(240.0, &ns_key);
            super::ensure_default_macos_tray_position(&test_key);
            assert_eq!(defaults.doubleForKey(&ns_key), 240.0);
        });
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_tray_left_click_gesture_mapping() {
        use super::{macos_tray_left_click_action, MacosTrayLeftClickAction};
        use objc2_app_kit::NSEventModifierFlags;

        assert_eq!(
            macos_tray_left_click_action(NSEventModifierFlags::empty(), true),
            MacosTrayLeftClickAction::ShowMainWindow
        );
        assert_eq!(
            macos_tray_left_click_action(NSEventModifierFlags::empty(), false),
            MacosTrayLeftClickAction::ShowMenu
        );
        assert_eq!(
            macos_tray_left_click_action(NSEventModifierFlags::Control, true),
            MacosTrayLeftClickAction::ShowMenu
        );
        for modifier in [
            NSEventModifierFlags::Shift,
            NSEventModifierFlags::Option,
            NSEventModifierFlags::Command,
        ] {
            for active in [true, false] {
                assert_eq!(
                    macos_tray_left_click_action(modifier, active),
                    MacosTrayLeftClickAction::Ignore
                );
            }
        }
        assert_eq!(
            macos_tray_left_click_action(
                NSEventModifierFlags::Control | NSEventModifierFlags::Command,
                true
            ),
            MacosTrayLeftClickAction::Ignore
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_workspace_open_needed_for_inactive_or_off_space_or_accessory() {
        let state =
            |was_active, on_active_space, came_from_accessory| super::MacosMainWindowFocusState {
                was_active,
                on_active_space,
                came_from_accessory,
            };
        assert!(!super::macos_needs_workspace_open(state(true, true, false)));
        assert!(super::macos_needs_workspace_open(state(false, true, false)));
        assert!(super::macos_needs_workspace_open(state(true, false, false)));
        assert!(super::macos_needs_workspace_open(state(true, true, true)));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_app_bundle_extension_only_accepts_app_bundles() {
        assert!(super::is_macos_app_bundle_extension(Some("app")));
        assert!(super::is_macos_app_bundle_extension(Some("APP")));
        assert!(!super::is_macos_app_bundle_extension(None));
        assert!(!super::is_macos_app_bundle_extension(Some("")));
        assert!(!super::is_macos_app_bundle_extension(Some("debug")));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_workspace_open_gate_blocks_duplicates_and_recovers() {
        use std::time::Duration;

        let start = std::time::Instant::now();
        let mut gate = super::MacosWorkspaceOpenGate::default();

        let first = gate.try_begin(start).expect("first request allowed");
        assert!(
            gate.try_begin(start + Duration::from_millis(100)).is_none(),
            "in-flight request must block duplicates"
        );

        // A lost completion expires after the stale timeout and lets a new
        // request through with a distinct id.
        let after_stale =
            start + super::MACOS_WORKSPACE_OPEN_STALE_AFTER + Duration::from_millis(1);
        let second = gate
            .try_begin(after_stale)
            .expect("stale in-flight request must expire");
        assert_ne!(first, second);

        // The abandoned request's late completion must not clear the newer one.
        gate.finish(first);
        assert!(gate.in_flight.is_some());

        // Cooldown prevents a completion-triggered Reopen from immediately
        // starting another workspace-open request.
        gate.finish(second);
        assert!(gate
            .try_begin(after_stale + Duration::from_millis(100))
            .is_none());
        assert!(gate
            .try_begin(
                after_stale + super::MACOS_WORKSPACE_OPEN_COOLDOWN + Duration::from_millis(1)
            )
            .is_some());
    }
}
