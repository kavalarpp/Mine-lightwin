use crate::win_util::to_wide;
use rust_taskbar::config::TaskbarPosition;
use rust_taskbar::layout::{compute_docked_rects, RectI};
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MonitorFromWindow, HDC, HMONITOR, MONITORINFO,
    MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Shell::{
    SHAppBarMessage, SHQueryUserNotificationState, ABE_BOTTOM, ABE_TOP, ABM_NEW, ABM_QUERYPOS,
    ABM_REMOVE, ABM_SETPOS, APPBARDATA, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetClassNameW, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, IsZoomed, ShowWindow,
    SystemParametersInfoW, SPIF_SENDCHANGE, SPI_SETWORKAREA, SW_HIDE, SW_SHOW,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, GWL_STYLE, WS_CAPTION, WS_THICKFRAME,
};

static NATIVE_HIDDEN: AtomicBool = AtomicBool::new(false);

fn find_native_taskbar_hwnds() -> Vec<HWND> {
    let mut hwnds = Vec::new();
    let own_pid = unsafe { GetCurrentProcessId() };
    unsafe {
        for cls in ["Shell_TrayWnd", "System_TrayWnd", "Shell_SecondaryTrayWnd"] {
            let cls_w = to_wide(cls);
            let mut prev = HWND::default();
            for _ in 0..16 {
                match FindWindowExW(None, prev, PCWSTR(cls_w.as_ptr()), PCWSTR::null()) {
                    Ok(h) if !h.0.is_null() => {
                        prev = h;
                        let mut pid = 0u32;
                        GetWindowThreadProcessId(h, Some(&mut pid));
                        if pid != own_pid && !hwnds.iter().any(|x: &HWND| x.0 == h.0) {
                            hwnds.push(h);
                        }
                    }
                    _ => break,
                }
            }
        }
    }
    hwnds
}

pub fn hide_native_taskbars() {
    NATIVE_HIDDEN.store(true, Ordering::SeqCst);
    for hwnd in find_native_taskbar_hwnds() {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

/// Checks whether Explorer re-showed any native taskbar window and hides it again.
pub fn ensure_native_taskbars_hidden() {
    for hwnd in find_native_taskbar_hwnds() {
        unsafe {
            if IsWindowVisible(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
    }
}

pub fn show_native_taskbars() {
    NATIVE_HIDDEN.store(false, Ordering::SeqCst);
    for hwnd in find_native_taskbar_hwnds() {
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
    }
}

/// Restores native Windows taskbars if they were hidden by this process (safe to call from panic/exit handlers).
pub fn ensure_native_taskbars_restored() {
    if NATIVE_HIDDEN.load(Ordering::SeqCst) {
        show_native_taskbars();
    }
}

/// Unconditionally restores native Windows taskbars (e.g. for `--restore-native`).
#[allow(dead_code)]
pub fn force_restore_native_taskbars() {
    show_native_taskbars();
}

pub struct NativeTaskbarGuard {
    active: bool,
}

impl NativeTaskbarGuard {
    pub fn new(hide: bool) -> Self {
        if hide {
            hide_native_taskbars();
        }
        Self { active: hide }
    }
}

impl Drop for NativeTaskbarGuard {
    fn drop(&mut self) {
        if self.active {
            show_native_taskbars();
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct MonitorRect {
    pub rc_monitor: RECT,
    pub rc_work: RECT,
    pub is_primary: bool,
}

pub fn enumerate_monitors() -> Vec<MonitorRect> {
    unsafe extern "system" fn cb(
        hmon: HMONITOR,
        _hdc: HDC,
        _rc: *mut RECT,
        data: LPARAM,
    ) -> windows::Win32::Foundation::BOOL {
        let list = &mut *(data.0 as *mut Vec<MonitorRect>);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            list.push(MonitorRect {
                rc_monitor: mi.rcMonitor,
                rc_work: mi.rcWork,
                is_primary: (mi.dwFlags & 1) != 0,
            });
        }
        windows::Win32::Foundation::BOOL(1)
    }

    let mut monitors = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(cb),
            LPARAM(&mut monitors as *mut _ as isize),
        );
    }
    monitors
}

fn rect_i_to_win(r: RectI) -> RECT {
    RECT {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    }
}

fn rect_eq(a: RECT, b: RECT) -> bool {
    a.left == b.left && a.top == b.top && a.right == b.right && a.bottom == b.bottom
}

pub struct AppBarRegistration {
    hwnd: HWND,
    registered: bool,
    original_workareas: Vec<(RECT, RECT)>,
    /// Work-area reservations Win-Lite currently owns, per monitor rect. Explorer
    /// (re)starting can reset the system work area AFTER we (re)dock — resetting
    /// `SPI_GETWORKAREA` to the full monitor — and nothing else re-asserts it, so
    /// maximized apps keep the strip underneath the bar. `heal_workareas` compares
    /// live work areas against these and re-claims any that were lost.
    reserved_workareas: Vec<(RECT, RECT)>,
    /// Last (monitor, desired work rect, timestamp, consecutive attempts) for
    /// `heal_workareas`, so we back off instead of spamming SPI_SETWORKAREA
    /// every tick while still recovering if Explorer takes the strip back later.
    last_heal_attempt: Option<(RECT, RECT, Instant, u8)>,
}

impl AppBarRegistration {
    pub fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            registered: false,
            original_workareas: Vec::new(),
            reserved_workareas: Vec::new(),
            last_heal_attempt: None,
        }
    }

    fn record_original_workarea(&mut self, monitor_rect: RECT, work_rect: RECT) {
        if !self
            .original_workareas
            .iter()
            .any(|(m, _)| rect_eq(*m, monitor_rect))
        {
            self.original_workareas.push((monitor_rect, work_rect));
        }
    }

    /// Records (or replaces) the work-area reservation we own on `monitor_rect`.
    /// A reservation equal to the full monitor is NOT a reservation (e.g. auto-hide
    /// released the strip), so it just drops any previous entry for that monitor.
    fn record_reserved_workarea(&mut self, monitor_rect: RECT, work_rect: RECT) {
        self.reserved_workareas
            .retain(|(m, _)| !rect_eq(*m, monitor_rect));
        if !rect_eq(monitor_rect, work_rect) {
            self.reserved_workareas.push((monitor_rect, work_rect));
        }
        if let Some((m, _, _, _)) = self.last_heal_attempt {
            if rect_eq(m, monitor_rect) {
                self.last_heal_attempt = None;
            }
        }
    }

    pub(crate) fn write_debug_snapshot(line: &str) {
        let log_dir = rust_taskbar::config::Config::data_dir();
        let _ = std::fs::create_dir_all(&log_dir);
        let _ = std::fs::write(log_dir.join("bar_debug.log"), line);
    }

    fn set_workarea(work_rc: RECT) {
        let mut rc = work_rc;
        unsafe {
            let _ = SystemParametersInfoW(
                SPI_SETWORKAREA,
                0,
                Some(&mut rc as *mut _ as *mut c_void),
                SPIF_SENDCHANGE,
            );
        }
    }

    /// Re-asserts every work-area reservation we own whose strip Explorer took back
    /// (e.g. an explorer.exe restart resets the work area to the full monitor after
    /// `TaskbarCreated` has already been handled, leaving maximized windows extending
    /// underneath the bar). Returns `true` if anything had to be healed, in which
    /// case the caller should repaint; other apps' windows are NEVER moved
    /// directly (round 16 tried nudging maximized windows and they vanished).
    /// Cheap no-op when all reservations are intact.
    ///
    /// Round 19 hardening: Windows reports ONE work area for an adjacent-monitor
    /// span, and other apps may own strips of their own, so an exact-rect compare
    /// can *never* match there — the old code then re-asserted SPI_SETWORKAREA on
    /// literally every guardian tick and post-dock retry (0/300/1000/2500 ms).
    /// Each re-assertion broadcasts WM_SETTINGCHANGE system-wide and maximized
    /// apps re-fit on receipt, so windows thrashed (and very plausibly crashed)
    /// "a lot since the change". Now we heal only when OUR strip (the edge our
    /// bar occupies) has actually been taken back, and never assert the same
    /// desired rect twice.
    pub fn heal_workareas(&mut self, monitors: &[MonitorRect]) -> bool {
        if self.reserved_workareas.is_empty() {
            return false;
        }
        let mut healed = false;
        let reserved = self.reserved_workareas.clone();
        for (mon_rc, want_work) in reserved {
            let live = monitors
                .iter()
                .find(|m| rect_eq(m.rc_monitor, mon_rc))
                .map(|m| m.rc_work);
            match live {
                // Monitor gone: drop the stale reservation.
                None => {
                    self.reserved_workareas
                        .retain(|(m, _)| !rect_eq(*m, mon_rc));
                }
                Some(live_work) if rect_eq(live_work, want_work) => {
                    if let Some((m, _, _, _)) = self.last_heal_attempt {
                        if rect_eq(m, mon_rc) {
                            self.last_heal_attempt = None;
                        }
                    }
                }
                Some(live_work) => {
                    // Strip check: how far short of the monitor does the live
                    // work area stop on the edge our bar lives on? Intact when
                    // it stops at least as far as our reservation wants.
                    let want_bottom_inset = mon_rc.bottom - want_work.bottom;
                    let want_top_inset = want_work.top - mon_rc.top;
                    let live_bottom_inset = mon_rc.bottom - live_work.bottom;
                    let live_top_inset = live_work.top - mon_rc.top;
                    let strip_intact = (want_bottom_inset > 0
                        && live_bottom_inset >= want_bottom_inset)
                        || (want_top_inset > 0 && live_top_inset >= want_top_inset);
                    if strip_intact {
                        if let Some((m, _, _, _)) = self.last_heal_attempt {
                            if rect_eq(m, mon_rc) {
                                self.last_heal_attempt = None;
                            }
                        }
                        continue;
                    }
                    let now = Instant::now();
                    let next_count = match self.last_heal_attempt {
                        Some((m, w, at, count))
                            if rect_eq(m, mon_rc) && rect_eq(w, want_work) =>
                        {
                            if count >= 4
                                || now.saturating_duration_since(at) < Duration::from_secs(10)
                            {
                                continue;
                            }
                            count.saturating_add(1)
                        }
                        _ => 1,
                    };
                    Self::set_workarea(want_work);
                    self.last_heal_attempt = Some((mon_rc, want_work, now, next_count));
                    Self::write_debug_snapshot(&format!(
                        "event=heal count={next_count} mon=({},{},{},{}) live_work=({},{},{},{}) want_work=({},{},{},{})\n",
                        mon_rc.left, mon_rc.top, mon_rc.right, mon_rc.bottom,
                        live_work.left, live_work.top, live_work.right, live_work.bottom,
                        want_work.left, want_work.top, want_work.right, want_work.bottom,
                    ));
                    healed = true;
                }
            }
        }
        healed
    }

    /// Computes bar rect and reserves desktop work area on a secondary monitor without registering
    /// a second Win32 AppBar slot.
    #[allow(dead_code)]
    pub fn reserve_secondary_monitor_workarea(
        &mut self,
        mon: MonitorRect,
        pos: TaskbarPosition,
        bar_height: i32,
    ) -> RECT {
        let mon_i = RectI::new(
            mon.rc_monitor.left,
            mon.rc_monitor.top,
            mon.rc_monitor.right,
            mon.rc_monitor.bottom,
        );
        let (bar_i, work_i) = compute_docked_rects(mon_i, pos, bar_height);
        let bar_rc = rect_i_to_win(bar_i);
        let mut work_rc = rect_i_to_win(work_i);
        self.record_original_workarea(mon.rc_monitor, mon.rc_work);
        self.record_reserved_workarea(mon.rc_monitor, work_rc);
        if !rect_eq(mon.rc_work, work_rc) {
            Self::set_workarea(work_rc);
        }
        bar_rc
    }

    /// Computes bar rect and reserves desktop work area.
    /// When `hide_native` is true, avoids `SHAppBarMessage(ABM_NEW / ABM_SETPOS)` because the hidden
    /// native `Shell_TrayWnd` still owns the bottom AppBar slot in `explorer.exe` and causes
    /// `ABM_SETPOS` to collapse the docked height to 0.
    pub fn dock_on_monitor(
        &mut self,
        hide_native: bool,
        mon: MonitorRect,
        pos: TaskbarPosition,
        bar_height: i32,
        callback_msg: u32,
    ) -> RECT {
        let mon_i = RectI::new(
            mon.rc_monitor.left,
            mon.rc_monitor.top,
            mon.rc_monitor.right,
            mon.rc_monitor.bottom,
        );
        let (bar_i, work_i) = compute_docked_rects(mon_i, pos, bar_height);
        let bar_rc = rect_i_to_win(bar_i);
        let mut work_rc = rect_i_to_win(work_i);
        let desired_h = bar_i.height();

        if hide_native {
            unsafe {
                if self.registered {
                    let mut abd = APPBARDATA {
                        cbSize: size_of::<APPBARDATA>() as u32,
                        hWnd: self.hwnd,
                        ..Default::default()
                    };
                    let _ = SHAppBarMessage(ABM_REMOVE, &mut abd);
                    self.registered = false;
                }
                self.record_original_workarea(mon.rc_monitor, mon.rc_work);
                self.record_reserved_workarea(mon.rc_monitor, work_rc);
                if !rect_eq(mon.rc_work, work_rc) {
                    Self::set_workarea(work_rc);
                }
            }
            return bar_rc;
        }

        let edge = match pos {
            TaskbarPosition::Bottom => ABE_BOTTOM,
            TaskbarPosition::Top => ABE_TOP,
        };

        unsafe {
            let mut abd = APPBARDATA {
                cbSize: size_of::<APPBARDATA>() as u32,
                hWnd: self.hwnd,
                uCallbackMessage: callback_msg,
                uEdge: edge,
                rc: bar_rc,
                lParam: LPARAM(0),
            };

            if !self.registered {
                let res = SHAppBarMessage(ABM_NEW, &mut abd);
                self.registered = res != 0;
            }

            if self.registered {
                let _ = SHAppBarMessage(ABM_QUERYPOS, &mut abd);
                match pos {
                    TaskbarPosition::Bottom => {
                        abd.rc.top = abd.rc.bottom - desired_h;
                    }
                    TaskbarPosition::Top => {
                        abd.rc.bottom = abd.rc.top + desired_h;
                    }
                }
                abd.rc.left = mon.rc_monitor.left;
                abd.rc.right = mon.rc_monitor.right;
                let _ = SHAppBarMessage(ABM_SETPOS, &mut abd);
                if abd.rc.bottom - abd.rc.top >= desired_h / 2 {
                    // Registering an AppBar (ABM_SETPOS) makes Windows compute the
                    // work area from OUR rect, so that rect IS the reservation to heal.
                    self.record_original_workarea(mon.rc_monitor, mon.rc_work);
                    // ABM_SETPOS made Windows derive rcWork from OUR bar rect, so
                    // the owned work rect is the MONITOR MINUS that bar rect
                    // (= work_rc here), NOT abd.rc. Recording the bar rect made
                    // heal_workareas set the work area to the thin bar strip,
                    // collapsing every maximized app (round 16 bug).
                    self.record_reserved_workarea(mon.rc_monitor, work_rc);
                    return abd.rc;
                }
            }

            self.record_original_workarea(mon.rc_monitor, mon.rc_work);
            self.record_reserved_workarea(mon.rc_monitor, work_rc);
            Self::set_workarea(work_rc);
        }

        bar_rc
    }

    pub fn unregister(&mut self) {
        unsafe {
            if self.registered {
                let mut abd = APPBARDATA {
                    cbSize: size_of::<APPBARDATA>() as u32,
                    hWnd: self.hwnd,
                    ..Default::default()
                };
                let _ = SHAppBarMessage(ABM_REMOVE, &mut abd);
                self.registered = false;
            }
            for (_, mut orig_work) in self.original_workareas.drain(..) {
                let _ = SystemParametersInfoW(
                    SPI_SETWORKAREA,
                    0,
                    Some(&mut orig_work as *mut _ as *mut c_void),
                    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(SPIF_SENDCHANGE.0),
                );
            }
            self.reserved_workareas.clear();
        }
    }

    /// Restores the full monitor work area when auto-hide is enabled so maximized apps
    /// can occupy the full screen height, while remembering the original work area to restore
    /// when auto-hide is turned off or the taskbar exits.
    pub fn release_workarea_for_autohide(&mut self, mon: MonitorRect) {
        unsafe {
            if self.registered {
                let mut abd = APPBARDATA {
                    cbSize: size_of::<APPBARDATA>() as u32,
                    hWnd: self.hwnd,
                    ..Default::default()
                };
                let _ = SHAppBarMessage(ABM_REMOVE, &mut abd);
                self.registered = false;
            }
            self.record_original_workarea(mon.rc_monitor, mon.rc_work);
            // Auto-hide deliberately owns the FULL work area now: not a reservation.
            self.record_reserved_workarea(mon.rc_monitor, mon.rc_monitor);
            if !rect_eq(mon.rc_work, mon.rc_monitor) {
                let mut full_work = mon.rc_monitor;
                let _ = SystemParametersInfoW(
                    SPI_SETWORKAREA,
                    0,
                    Some(&mut full_work as *mut _ as *mut c_void),
                    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(SPIF_SENDCHANGE.0),
                );
            }
        }
    }
}

impl Drop for AppBarRegistration {
    fn drop(&mut self) {
        self.unregister();
    }
}

/// Returns `true` when Windows reports an exclusive Direct3D/Vulkan fullscreen presentation.
#[allow(dead_code)]
pub fn is_any_d3d_fullscreen() -> bool {
    matches!(
        unsafe { SHQueryUserNotificationState() },
        Ok(QUNS_RUNNING_D3D_FULL_SCREEN)
    )
}

/// Returns `true` when the foreground window covers the entire monitor (e.g. fullscreen game/video),
/// ignoring desktop shell surfaces (`Progman`, `WorkerW`, native trays) and our own process.
pub fn is_foreground_fullscreen_on_monitor(mon: RECT, own_pid: u32) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() || !IsWindowVisible(fg).as_bool() || IsIconic(fg).as_bool() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == 0 || pid == own_pid {
            return false;
        }
        let mut cls_buf = [0u16; 64];
        let clen = GetClassNameW(fg, &mut cls_buf);
        let cls = String::from_utf16_lossy(&cls_buf[..clen.max(0) as usize]);
        if matches!(
            cls.as_str(),
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "System_TrayWnd"
                | "Shell_SecondaryTrayWnd"
        ) {
            return false;
        }

        // Only lower the bar on the monitor that actually hosts the foreground window.
        let hmon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(hmon, &mut mi).as_bool() || !rect_eq(mi.rcMonitor, mon) {
            return false;
        }

        // NOTE: SHQueryUserNotificationState() == QUNS_APP is deliberately NOT
        // treated as fullscreen on its own. QUNS_APP is a loose "an app is
        // running / may be presenting" state that Windows also reports for
        // ordinary maximized desktop apps (browsers, messengers, video apps);
        // trusting it made every maximized app hide the bar and cover our strip.
        // Exclusive D3D/Vulkan fullscreen still shows up below as a borderless
        // window covering the whole monitor, so geometry is the gate, not QUNS.

        // Ordinary maximized desktop windows (Chrome, VS Code, Explorer, Terminal) expand to cover
        // the full monitor when taskbar auto-hide releases the work area; they must not trigger
        // fullscreen-game hiding. Chrome's F11 / video fullscreen is borderless (no WS_CAPTION /
        // WS_THICKFRAME) yet may keep WS_MAXIMIZE set, so decide by style, not IsZoomed:
        // a maximized app window still has a caption + thick frame, a fullscreen one does not.
        let style = unsafe { GetWindowLongPtrW(fg, GWL_STYLE) } as u32;
        let borderless = style & (WS_CAPTION.0 | WS_THICKFRAME.0) == 0;
        if IsZoomed(fg).as_bool() && !borderless {
            return false;
        }
        // Any framed window is an ordinary app (even if it covers the monitor
        // because the work area strips a side, or an Electron/Chromium
        // maximized window reports odd zoom state) — never fullscreen content.
        // True borderless fullscreen (F11 video, borderless-windowed games) has
        // neither WS_CAPTION nor WS_THICKFRAME, so this cannot miss it.
        if !borderless {
            return false;
        }

        // Use DWM extended frame bounds to exclude Windows 11's invisible 7px shadow frame so
        // ordinary maximized desktop windows never trigger false fullscreen hiding.
        let mut rc = RECT::default();
        let got_dwm = DwmGetWindowAttribute(
            fg,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rc as *mut _ as *mut c_void,
            size_of::<RECT>() as u32,
        )
        .is_ok();
        if !got_dwm && GetWindowRect(fg, &mut rc).is_err() {
            return false;
        }
        let covers = rc.left <= mon.left + 1
            && rc.top <= mon.top + 1
            && rc.right >= mon.right - 1
            && rc.bottom >= mon.bottom - 1;
        if covers {
            let zoomed = IsZoomed(fg).as_bool();
            AppBarRegistration::write_debug_snapshot(&format!(
                "event=fs_detect cls={cls} style=0x{style:x} zoomed={zoomed} rc=({},{},{},{}) mon=({},{},{},{}) work=({},{},{},{})\n",
                rc.left, rc.top, rc.right, rc.bottom,
                mon.left, mon.top, mon.right, mon.bottom,
                mi.rcWork.left, mi.rcWork.top, mi.rcWork.right, mi.rcWork.bottom,
            ));
        }
        covers
    }
}
