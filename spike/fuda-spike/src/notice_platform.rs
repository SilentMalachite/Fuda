use std::cell::Cell;

use slint::LogicalSize;
use slint::winit_030::{WinitWindowAccessor, winit};

use crate::notice::{NoticeGeometry, WorkArea};

thread_local! {
    /// `NoticeWindow::new()` を呼ぶ直前だけ `true` にして、winit の初期ウィンドウ属性を知らせの窓向けに調整する
    static CREATING_NOTICE_WINDOW: Cell<bool> = const { Cell::new(false) };
}

struct CreationFlagGuard(bool);

impl Drop for CreationFlagGuard {
    fn drop(&mut self) {
        CREATING_NOTICE_WINDOW.with(|flag| flag.set(self.0));
    }
}

/// 知らせの窓を作成するスコープ内だけ `CREATING_NOTICE_WINDOW` を有効化する
pub fn with_notice_window_creation<T>(f: impl FnOnce() -> T) -> T {
    let prev = CREATING_NOTICE_WINDOW.with(|flag| {
        let prev = flag.get();
        flag.set(true);
        prev
    });
    let _guard = CreationFlagGuard(prev);
    f()
}

/// winit バックエンドを選択し、知らせの窓用の初期ウィンドウ属性フックを登録する
pub fn configure_winit_backend() -> anyhow::Result<()> {
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .with_winit_window_attributes_hook(|mut attrs| {
            if CREATING_NOTICE_WINDOW.with(Cell::get) {
                attrs = attrs.with_active(false).with_resizable(false);

                #[cfg(target_os = "macos")]
                {
                    use winit::platform::macos::WindowAttributesExtMacOS;
                    // 影なし（SPEC §2 原則 10）かつ初回クリックからボタンに反応できるようにする
                    attrs = attrs.with_accepts_first_mouse(true).with_has_shadow(false);
                }

                #[cfg(target_os = "windows")]
                {
                    use winit::platform::windows::WindowAttributesExtWindows;
                    attrs = attrs.with_skip_taskbar(true);
                }
            }
            attrs
        })
        .select()?;
    Ok(())
}

/// メインウィンドウの表示状態に応じて対象ディスプレイ（表示中はその画面、最小化・非表示時は主画面）の作業領域を取得する
pub fn resolve_target_work_area(
    main_window: &slint::Window,
    notice_window: &slint::Window,
) -> WorkArea {
    let main_visible_and_unminimized = main_window.is_visible()
        && main_window
            .with_winit_window(|w| {
                w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false)
            })
            .unwrap_or(false);

    let target_monitor = if main_visible_and_unminimized {
        main_window
            .with_winit_window(|w| w.current_monitor().or_else(|| w.primary_monitor()))
            .flatten()
    } else {
        main_window
            .with_winit_window(|w| w.primary_monitor().or_else(|| w.current_monitor()))
            .flatten()
            .or_else(|| {
                notice_window
                    .with_winit_window(|w| w.primary_monitor().or_else(|| w.current_monitor()))
                    .flatten()
            })
    };

    if let Some(monitor) = target_monitor {
        let is_primary = main_window
            .with_winit_window(|w| {
                w.primary_monitor()
                    .is_some_and(|primary| primary == monitor)
            })
            .or_else(|| {
                notice_window.with_winit_window(|w| {
                    w.primary_monitor()
                        .is_some_and(|primary| primary == monitor)
                })
            })
            .unwrap_or(true);
        return work_area_from_monitor(&monitor, is_primary);
    }

    WorkArea {
        left: 0.0,
        top: 0.0,
        width: 1280.0,
        height: 720.0,
        full_width: 1280.0,
        full_height: 720.0,
        scale_factor: 1.0,
        display_name: "既定ディスプレイ（取得前フォールバック）".to_string(),
        is_primary: true,
    }
}

fn work_area_from_monitor(monitor: &winit::monitor::MonitorHandle, is_primary: bool) -> WorkArea {
    #[cfg(target_os = "macos")]
    if let Some(area) = macos::work_area_for_monitor(monitor, is_primary) {
        return area;
    }

    #[cfg(target_os = "windows")]
    if let Some(area) = windows::work_area_for_monitor(monitor, is_primary) {
        return area;
    }

    let scale = monitor.scale_factor().max(1.0);
    let pos = monitor.position().to_logical::<f64>(scale);
    let size = monitor.size().to_logical::<f64>(scale);
    WorkArea {
        left: pos.x,
        top: pos.y,
        width: size.width,
        height: size.height,
        full_width: size.width,
        full_height: size.height,
        scale_factor: scale,
        display_name: monitor.name().unwrap_or_else(|| "ディスプレイ".to_string()),
        is_primary,
    }
}

/// 知らせの窓をサイズ更新してから対象隅へ配置する
/// macOS の `set_outer_position` は現在の窓高さを使って Y 座標を反転するため、必ず `set_size` を先に呼ぶ
fn apply_size_and_position(notice_window: &slint::Window, geom: &NoticeGeometry) {
    notice_window.set_size(LogicalSize::new(geom.width, geom.height));
    let _ = notice_window.with_winit_window(|w| {
        w.set_outer_position(winit::dpi::LogicalPosition::new(geom.x, geom.y));
    });
}

/// 知らせの窓をフォーカスを奪わず最前面に表示し、確認結果を日本語で返す
pub fn show_notice_without_activating(
    notice_window: &slint::Window,
    geom: &NoticeGeometry,
) -> anyhow::Result<String> {
    #[cfg(target_os = "macos")]
    {
        macos::show_notice_without_activating(notice_window, geom)
    }

    #[cfg(target_os = "windows")]
    {
        windows::show_notice_without_activating(notice_window, geom)
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        apply_size_and_position(notice_window, geom);
        notice_window.show()?;
        Ok("知らせの窓を表示しました（他OSフォールバック）".to_string())
    }
}

/// すでに表示中の知らせの窓の位置と大きさを再計算結果に合わせて更新する
pub fn reposition_visible_notice(notice_window: &slint::Window, geom: &NoticeGeometry) {
    apply_size_and_position(notice_window, geom);
    #[cfg(target_os = "macos")]
    macos::ensure_floating_attributes(notice_window);
}

/// ユーザーが明示操作したときに知らせの窓へキーボードフォーカスを移す
pub fn focus_notice_window_explicitly(notice_window: &slint::Window) -> String {
    #[cfg(target_os = "macos")]
    {
        macos::focus_notice_window_explicitly(notice_window)
    }

    #[cfg(not(target_os = "macos"))]
    {
        let focused = notice_window
            .with_winit_window(|w| w.focus_window())
            .is_some();
        if focused {
            "知らせの窓へフォーカスを移動しました".to_string()
        } else {
            "知らせの窓が非表示のためフォーカスを移動できませんでした".to_string()
        }
    }
}

/// 「開く」操作時にメインウィンドウを手前へ出す
pub fn bring_main_window_to_front(main_window: &slint::Window) -> anyhow::Result<()> {
    let _ = main_window.with_winit_window(|w| w.set_minimized(false));
    main_window.show()?;
    let _ = main_window.with_winit_window(|w| w.focus_window());
    #[cfg(target_os = "macos")]
    macos::activate_app();
    Ok(())
}

/// メインウィンドウを最小化する（最小化中の知らせ表示テスト用）
pub fn minimize_main_window(main_window: &slint::Window) -> bool {
    main_window
        .with_winit_window(|w| w.set_minimized(true))
        .is_some()
}

/// 現在のウィンドウフォーカス状態の要約を返す
pub fn current_focus_summary(main_window: &slint::Window, notice_window: &slint::Window) -> String {
    #[cfg(target_os = "macos")]
    {
        macos::current_focus_summary(main_window, notice_window)
    }

    #[cfg(not(target_os = "macos"))]
    {
        let main_focused = main_window
            .with_winit_window(|w| w.has_focus())
            .unwrap_or(false);
        let notice_focused = notice_window
            .with_winit_window(|w| w.has_focus())
            .unwrap_or(false);
        format!("メイン窓 focus={main_focused} / 知らせ窓 focus={notice_focused}")
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::cell::Cell;
    use std::ffi::c_void;
    use std::sync::Once;
    use std::sync::atomic::{AtomicPtr, Ordering};

    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
    use objc2::sel;
    use objc2_app_kit::{
        NSApplication, NSFloatingWindowLevel, NSScreen, NSView, NSWindow,
        NSWindowCollectionBehavior,
    };
    use objc2_foundation::{MainThreadMarker, NSNumber, NSString, ns_string};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use slint::winit_030::{WinitWindowAccessor, winit};
    use winit::platform::macos::MonitorHandleExtMacOS;

    use super::apply_size_and_position;
    use crate::notice::{NoticeGeometry, WorkArea};

    /// スレッドローカルでキーウィンドウ化を一時抑止する対象（0=抑止なし, usize::MAX=このスレッドで生成中も抑止, それ以外=対象 NSWindow アドレス）
    const SUPPRESS_NONE: usize = 0;
    const SUPPRESS_ANY: usize = usize::MAX;

    thread_local! {
        static SUPPRESS_KEY_TARGET: Cell<usize> = const { Cell::new(SUPPRESS_NONE) };
    }

    static HOOK_ONCE: Once = Once::new();
    static ORIG_CAN_BECOME_KEY: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
    static ORIG_CAN_BECOME_MAIN: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

    type BoolGetterFn = unsafe extern "C-unwind" fn(*const AnyObject, Sel) -> Bool;

    struct SuppressKeyGuard(usize);

    impl Drop for SuppressKeyGuard {
        fn drop(&mut self) {
            SUPPRESS_KEY_TARGET.with(|target| target.set(self.0));
        }
    }

    fn should_suppress_key_for(this: *const AnyObject) -> bool {
        let target = SUPPRESS_KEY_TARGET.with(Cell::get);
        target == SUPPRESS_ANY || (target != SUPPRESS_NONE && target == (this as usize))
    }

    unsafe extern "C-unwind" fn hooked_can_become_key_window(
        this: *const AnyObject,
        cmd: Sel,
    ) -> Bool {
        if should_suppress_key_for(this) {
            return Bool::NO;
        }
        let orig = ORIG_CAN_BECOME_KEY.load(Ordering::Acquire);
        if orig.is_null() {
            return Bool::YES;
        }
        let func: BoolGetterFn = unsafe { core::mem::transmute(orig) };
        unsafe { func(this, cmd) }
    }

    unsafe extern "C-unwind" fn hooked_can_become_main_window(
        this: *const AnyObject,
        cmd: Sel,
    ) -> Bool {
        if should_suppress_key_for(this) {
            return Bool::NO;
        }
        let orig = ORIG_CAN_BECOME_MAIN.load(Ordering::Acquire);
        if orig.is_null() {
            return Bool::YES;
        }
        let func: BoolGetterFn = unsafe { core::mem::transmute(orig) };
        unsafe { func(this, cmd) }
    }

    /// `i-slint-backend-winit` の `set_visible(true)` が内部で呼ぶ `makeKeyAndOrderFront` で
    /// 知らせの窓がキーフォーカスを奪わないよう、`WinitWindow` のメソッドを 1 回だけフックする
    fn install_key_window_hook() {
        HOOK_ONCE.call_once(|| {
            let Some(cls) = AnyClass::get(c"WinitWindow") else {
                return;
            };
            let cls_mut = (cls as *const AnyClass).cast_mut();

            let key_sel = sel!(canBecomeKeyWindow);
            unsafe {
                let method = objc2::ffi::class_getInstanceMethod(cls_mut, key_sel);
                if !method.is_null() {
                    let new_imp: Imp =
                        core::mem::transmute::<BoolGetterFn, Imp>(hooked_can_become_key_window);
                    if let Some(prev) = objc2::ffi::method_setImplementation(method, new_imp) {
                        ORIG_CAN_BECOME_KEY
                            .store(prev as *const c_void as *mut c_void, Ordering::Release);
                    }
                }
            }

            let main_sel = sel!(canBecomeMainWindow);
            unsafe {
                let method = objc2::ffi::class_getInstanceMethod(cls_mut, main_sel);
                if !method.is_null() {
                    let new_imp: Imp =
                        core::mem::transmute::<BoolGetterFn, Imp>(hooked_can_become_main_window);
                    if let Some(prev) = objc2::ffi::method_setImplementation(method, new_imp) {
                        ORIG_CAN_BECOME_MAIN
                            .store(prev as *const c_void as *mut c_void, Ordering::Release);
                    }
                }
            }
        });
    }

    fn ns_window_from_winit(winit_window: &winit::window::Window) -> Option<Retained<NSWindow>> {
        let handle = winit_window.window_handle().ok()?;
        let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
            return None;
        };
        let ns_view: &NSView = unsafe { appkit.ns_view.cast().as_ref() };
        ns_view.window()
    }

    fn configure_ns_window_for_notice(ns_window: &NSWindow) {
        ns_window.setLevel(NSFloatingWindowLevel);
        ns_window.setHidesOnDeactivate(false);
        ns_window.setCanHide(false);
        ns_window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
    }

    /// すでに生成済みの知らせの窓へ最前面・Space 跨ぎ属性を適用する
    pub fn ensure_floating_attributes(notice_window: &slint::Window) {
        let _ = notice_window.with_winit_window(|w| {
            if let Some(ns_window) = ns_window_from_winit(w) {
                configure_ns_window_for_notice(&ns_window);
            }
        });
    }

    /// 指定ディスプレイに対応する `NSScreen::visibleFrame` をトップレフト原点へ変換して返す
    pub fn work_area_for_monitor(
        monitor: &winit::monitor::MonitorHandle,
        is_primary: bool,
    ) -> Option<WorkArea> {
        let mtm = MainThreadMarker::new()?;
        let screens = NSScreen::screens(mtm);
        let primary_height = screens.firstObject()?.frame().size.height;
        let target_id = monitor.native_id();

        let screen = screens.iter().find(|candidate| {
            let desc = candidate.deviceDescription();
            let key: &NSString = ns_string!("NSScreenNumber");
            desc.objectForKey(key)
                .and_then(|obj| obj.downcast::<NSNumber>().ok())
                .is_some_and(|num| num.as_u32() == target_id)
        })?;

        let visible = screen.visibleFrame();
        let full = screen.frame();
        let top = primary_height - (visible.origin.y + visible.size.height);

        Some(WorkArea {
            left: visible.origin.x,
            top,
            width: visible.size.width,
            height: visible.size.height,
            full_width: full.size.width,
            full_height: full.size.height,
            scale_factor: screen.backingScaleFactor(),
            display_name: screen.localizedName().to_string(),
            is_primary,
        })
    }

    pub fn show_notice_without_activating(
        notice_window: &slint::Window,
        geom: &NoticeGeometry,
    ) -> anyhow::Result<String> {
        install_key_window_hook();

        let ns_window_before = notice_window
            .with_winit_window(ns_window_from_winit)
            .flatten();
        if let Some(ns_win) = &ns_window_before {
            configure_ns_window_for_notice(ns_win);
        }

        let mtm = MainThreadMarker::new();
        let app_active_before = mtm
            .map(|m| NSApplication::sharedApplication(m).isActive())
            .unwrap_or(false);
        let key_before_addr = mtm
            .and_then(|m| NSApplication::sharedApplication(m).keyWindow())
            .map(|w| Retained::as_ptr(&w) as usize);

        apply_size_and_position(notice_window, geom);

        let target_addr = ns_window_before
            .as_ref()
            .map_or(SUPPRESS_ANY, |w| Retained::as_ptr(w) as usize);
        let prev_target = SUPPRESS_KEY_TARGET.with(|cell| {
            let prev = cell.get();
            cell.set(target_addr);
            prev
        });
        let show_result = {
            let _guard = SuppressKeyGuard(prev_target);
            notice_window.show()
        };
        show_result?;

        let ns_window_after = notice_window
            .with_winit_window(ns_window_from_winit)
            .flatten();
        if let Some(ns_win) = &ns_window_after {
            configure_ns_window_for_notice(ns_win);
            // 他アプリが前面、またはメインウィンドウ最小化時でも前面に表示する
            ns_win.orderFrontRegardless();
        }
        apply_size_and_position(notice_window, geom);

        let app_active_after = mtm
            .map(|m| NSApplication::sharedApplication(m).isActive())
            .unwrap_or(false);
        let key_after_addr = mtm
            .and_then(|m| NSApplication::sharedApplication(m).keyWindow())
            .map(|w| Retained::as_ptr(&w) as usize);
        let notice_is_key = ns_window_after.as_ref().is_some_and(|w| w.isKeyWindow());

        let app_unchanged = app_active_before == app_active_after;
        let key_unchanged = key_before_addr == key_after_addr && !notice_is_key;
        let status = if app_unchanged && key_unchanged {
            "フォーカス非奪取 OK"
        } else {
            "フォーカス変化を検知"
        };

        Ok(format!(
            "{status}（app active: {app_active_before} -> {app_active_after}, 知らせ窓 key={notice_is_key}）"
        ))
    }

    pub fn focus_notice_window_explicitly(notice_window: &slint::Window) -> String {
        let mut moved = false;
        let _ = notice_window.with_winit_window(|w| {
            if let Some(ns_win) = ns_window_from_winit(w) {
                configure_ns_window_for_notice(&ns_win);
                activate_app();
                ns_win.makeKeyAndOrderFront(None);
                moved = true;
            }
        });
        if moved {
            "知らせの窓をキーウィンドウ化しました（Tab / Enter / Space で操作できます）".to_string()
        } else {
            "知らせの窓が非表示のためフォーカスを移せませんでした".to_string()
        }
    }

    pub fn activate_app() {
        if let Some(mtm) = MainThreadMarker::new() {
            let app = NSApplication::sharedApplication(mtm);
            #[allow(deprecated)]
            app.activateIgnoringOtherApps(true);
        }
    }

    pub fn current_focus_summary(
        main_window: &slint::Window,
        notice_window: &slint::Window,
    ) -> String {
        let app_active = MainThreadMarker::new()
            .map(|m| NSApplication::sharedApplication(m).isActive())
            .unwrap_or(false);
        let main_key = main_window
            .with_winit_window(|w| ns_window_from_winit(w).is_some_and(|ns| ns.isKeyWindow()))
            .unwrap_or(false);
        let notice_key = notice_window
            .with_winit_window(|w| ns_window_from_winit(w).is_some_and(|ns| ns.isKeyWindow()))
            .unwrap_or(false);
        format!("app active={app_active} / メイン窓 key={main_key} / 知らせ窓 key={notice_key}")
    }
}

#[cfg(target_os = "windows")]
mod windows {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use slint::winit_030::{WinitWindowAccessor, winit};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITORINFO};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongPtrW, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SWP_SHOWWINDOW, SetWindowLongPtrW, SetWindowPos, WS_EX_NOACTIVATE,
    };
    use winit::platform::windows::MonitorHandleExtWindows;

    use super::apply_size_and_position;
    use crate::notice::{NoticeGeometry, WorkArea};

    pub fn work_area_for_monitor(
        monitor: &winit::monitor::MonitorHandle,
        is_primary: bool,
    ) -> Option<WorkArea> {
        let hmonitor = monitor.hmonitor();
        let mut info: MONITORINFO = unsafe { core::mem::zeroed() };
        info.cbSize = core::mem::size_of::<MONITORINFO>() as u32;
        let ok = unsafe { GetMonitorInfoW(hmonitor as _, &mut info) };
        if ok == 0 {
            return None;
        }
        let scale = monitor.scale_factor().max(1.0);
        let work = info.rcWork;
        let full = info.rcMonitor;
        Some(WorkArea {
            left: f64::from(work.left) / scale,
            top: f64::from(work.top) / scale,
            width: f64::from(work.right - work.left) / scale,
            height: f64::from(work.bottom - work.top) / scale,
            full_width: f64::from(full.right - full.left) / scale,
            full_height: f64::from(full.bottom - full.top) / scale,
            scale_factor: scale,
            display_name: monitor
                .name()
                .unwrap_or_else(|| "Windows Display".to_string()),
            is_primary,
        })
    }

    fn hwnd_from_winit(winit_window: &winit::window::Window) -> Option<HWND> {
        let handle = winit_window.window_handle().ok()?;
        let RawWindowHandle::Win32(win32) = handle.as_raw() else {
            return None;
        };
        Some(win32.hwnd.get() as HWND)
    }

    pub fn show_notice_without_activating(
        notice_window: &slint::Window,
        geom: &NoticeGeometry,
    ) -> anyhow::Result<String> {
        let prev_ex_style = notice_window
            .with_winit_window(|w| {
                hwnd_from_winit(w).map(|hwnd| unsafe {
                    let prev = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, prev | WS_EX_NOACTIVATE as isize);
                    (hwnd, prev)
                })
            })
            .flatten();

        apply_size_and_position(notice_window, geom);
        let show_res = notice_window.show();

        if let Some((hwnd, prev)) = prev_ex_style {
            unsafe {
                SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                // 表示後はクリックや Alt+Tab 等で明示的にフォーカスできるよう WS_EX_NOACTIVATE を戻す
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, prev);
            }
        }
        show_res?;

        let has_focus = notice_window
            .with_winit_window(|w| w.has_focus())
            .unwrap_or(false);
        Ok(format!(
            "Windows 非アクティブ表示実行（知らせ窓 focus={has_focus}）"
        ))
    }
}
