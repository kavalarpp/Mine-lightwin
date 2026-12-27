use crate::config::{AppAlignment, TaskbarPosition};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RectI {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl RectI {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub const fn width(self) -> i32 {
        let w = self.right - self.left;
        if w > 0 {
            w
        } else {
            0
        }
    }

    pub const fn height(self) -> i32 {
        let h = self.bottom - self.top;
        if h > 0 {
            h
        } else {
            0
        }
    }
}

/// Computes `(bar_rect, work_area_rect)` on a monitor so the bar has exact `bar_height` pixels
/// (clamped to `[24, mon.height() / 3]`) and does not overlap the reserved desktop work area.
pub fn compute_docked_rects(mon: RectI, pos: TaskbarPosition, bar_height: i32) -> (RectI, RectI) {
    let max_h = (mon.height() / 3).max(24);
    let h = bar_height.clamp(24, max_h);
    match pos {
        TaskbarPosition::Bottom => (
            RectI::new(mon.left, mon.bottom - h, mon.right, mon.bottom),
            RectI::new(mon.left, mon.top, mon.right, mon.bottom - h),
        ),
        TaskbarPosition::Top => (
            RectI::new(mon.left, mon.top, mon.right, mon.top + h),
            RectI::new(mon.left, mon.top + h, mon.right, mon.bottom),
        ),
    }
}

pub use win_lite_core::d2d::RectF;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarHitTarget {
    Start,
    TaskView,
    AppItem(usize),
    MediaBody,
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    TrayChevron,
    TrayIcon(usize),
    KeyboardLayout,
    QuickSettings,
    PerfStats,
    Clock,
    ShowDesktop,
    EmptyBar,
}

#[derive(Debug, Clone)]
pub struct BarLayout {
    pub bar_w: f32,
    pub bar_h: f32,
    pub scale: f32,
    pub start_rect: RectF,
    pub task_view_rect: Option<RectF>,
    pub app_rects: Vec<RectF>,
    pub media_rect: Option<RectF>,
    pub media_prev_rect: Option<RectF>,
    pub media_play_rect: Option<RectF>,
    pub media_next_rect: Option<RectF>,
    pub chevron_rect: Option<RectF>,
    pub tray_icon_rects: Vec<RectF>,
    pub keyboard_rect: Option<RectF>,
    pub quick_settings_rect: RectF,
    pub perf_rect: Option<RectF>,
    pub clock_rect: RectF,
    pub show_desktop_rect: RectF,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct LayoutOptions {
    pub alignment: AppAlignment,
    pub show_task_view: bool,
    pub show_tray_chevron: bool,
    pub show_keyboard_layout: bool,
    pub show_clock_seconds: bool,
    pub has_battery: bool,
    pub promoted_tray_count: usize,
    pub show_media_player: bool,
    pub media_compact: bool,
    pub show_perf_stats: bool,
}

impl BarLayout {
    pub fn compute(
        bar_w: f32,
        bar_h: f32,
        dpi_scale: f32,
        item_count: usize,
        opts: LayoutOptions,
    ) -> Self {
        let s = dpi_scale.max(0.75);
        let pad_v = (4.0 * s).round();
        let tile_h = (bar_h - pad_v * 2.0).max(24.0);
        let tile_w = (40.0 * s).round();
        let gap = (4.0 * s).round();
        let right_pad = (6.0 * s).round();

        // 1. Right-hand cluster (right-to-left) matching Windows 11 taskbar proportions
        let show_desktop_w = (6.0 * s).round();
        let show_desktop_rect = RectF::new(bar_w - show_desktop_w, 0.0, show_desktop_w, bar_h);

        let tray_gap = (2.0 * s).round();

        let clock_w = if opts.show_clock_seconds {
            (84.0 * s).round()
        } else {
            (68.0 * s).round()
        };
        let clock_x = show_desktop_rect.x - right_pad - clock_w;
        let clock_rect = RectF::new(clock_x, pad_v, clock_w, tile_h);

        let qs_w = if opts.has_battery {
            (70.0 * s).round()
        } else {
            (48.0 * s).round()
        };
        let qs_x = clock_rect.x - tray_gap - qs_w;
        let quick_settings_rect = RectF::new(qs_x, pad_v, qs_w, tile_h);

        // Keyboard/language indicator sits immediately LEFT of the
        // quick-settings pill (beside the Wi-Fi icon, but NOT part of
        // the pill). The perf readout sits left of the language.
        let keyboard_rect = if opts.show_keyboard_layout {
            let kb_w = (32.0 * s).round();
            let kb_x = quick_settings_rect.x - tray_gap - kb_w;
            Some(RectF::new(kb_x, pad_v, kb_w, tile_h))
        } else {
            None
        };

        // Optional live CPU/RAM/network readout, sitting left of the
        // language indicator (or left of the quick-settings pill).
        let perf_rect = if opts.show_perf_stats {
            let perf_w = (232.0 * s).round();
            let anchor_x = keyboard_rect.map(|r| r.x).unwrap_or(quick_settings_rect.x);
            let perf_x = (anchor_x - tray_gap - perf_w).max(0.0);
            Some(RectF::new(perf_x, pad_v, perf_w, tile_h))
        } else {
            None
        };

        // Right-to-left order (clock side -> left):
        //   [clock][quick settings/Wi-Fi][keyboard ENG][perf stats][promoted tray icons][chevron]
        let mut right_edge = perf_rect.map(|r| r.x).unwrap_or(quick_settings_rect.x);
        if let Some(kb) = keyboard_rect {
            right_edge = right_edge.min(kb.x);
        }

        let tray_icon_w = (24.0 * s).round();
        let mut tray_icon_rects = Vec::with_capacity(opts.promoted_tray_count);
        for _ in 0..opts.promoted_tray_count {
            let tx = right_edge - tray_gap - tray_icon_w;
            right_edge = tx;
            tray_icon_rects.push(RectF::new(tx, pad_v, tray_icon_w, tile_h));
        }
        tray_icon_rects.reverse();

        let chevron_rect = if opts.show_tray_chevron {
            let chev_w = (24.0 * s).round();
            let chev_x = right_edge - tray_gap - chev_w;
            right_edge = chev_x;
            Some(RectF::new(chev_x, pad_v, chev_w, tile_h))
        } else {
            None
        };

        // 2. Main button strip: [Start] [TaskView?] [AppItem 0..N]
        let left_margin = (10.0 * s).round();
        let tray_guard = (10.0 * s).round();
        let max_strip_right = (right_edge - tray_guard).max(left_margin + tile_w);

        let leading_count = 1 + usize::from(opts.show_task_view);
        let total_slots = leading_count + item_count;
        let full_strip_w = total_slots as f32 * tile_w + total_slots.saturating_sub(1) as f32 * gap;

        let mut strip_x = match opts.alignment {
            AppAlignment::Center => ((bar_w - full_strip_w) * 0.5).round(),
            AppAlignment::Left => left_margin,
        };
        if strip_x + full_strip_w > max_strip_right {
            strip_x = (max_strip_right - full_strip_w).max(left_margin);
        } else if strip_x < left_margin {
            strip_x = left_margin;
        }

        let mut cursor_x = strip_x;
        let start_rect = RectF::new(cursor_x, pad_v, tile_w, tile_h);
        cursor_x += tile_w + gap;

        let task_view_rect = if opts.show_task_view {
            let r = RectF::new(cursor_x, pad_v, tile_w, tile_h);
            cursor_x += tile_w + gap;
            Some(r)
        } else {
            None
        };

        let mut app_rects = Vec::with_capacity(item_count);
        for _ in 0..item_count {
            if cursor_x + tile_w > max_strip_right {
                break;
            }
            app_rects.push(RectF::new(cursor_x, pad_v, tile_w, tile_h));
            cursor_x += tile_w + gap;
        }

        let mut media_rect = None;
        let mut media_prev_rect = None;
        let mut media_play_rect = None;
        let mut media_next_rect = None;

        if opts.show_media_player {
            let guard = (12.0 * s).round();
            if opts.media_compact {
                let candidate = match opts.alignment {
                    AppAlignment::Center => {
                        let avail = start_rect.x - left_margin - guard;
                        if avail >= tile_w {
                            Some(RectF::new(left_margin, pad_v, tile_w, tile_h))
                        } else {
                            None
                        }
                    }
                    AppAlignment::Left => {
                        let strip_right = app_rects
                            .last()
                            .map(|r| r.x + r.w)
                            .or(task_view_rect.map(|r| r.x + r.w))
                            .unwrap_or(start_rect.x + start_rect.w);
                        let right_limit = right_edge - (8.0 * s).round();
                        let avail = right_limit - (strip_right + guard);
                        if avail >= tile_w {
                            Some(RectF::new(
                                (right_limit - tile_w).round(),
                                pad_v,
                                tile_w,
                                tile_h,
                            ))
                        } else {
                            None
                        }
                    }
                };
                media_rect = candidate;
            } else {
                let min_media_w = (120.0 * s).round();
                let max_media_w = (190.0 * s).round();
                let candidate = match opts.alignment {
                    AppAlignment::Center => {
                        let avail = start_rect.x - left_margin - guard;
                        if avail >= min_media_w {
                            let w = avail.min(max_media_w);
                            Some(RectF::new(left_margin, pad_v, w, tile_h))
                        } else {
                            None
                        }
                    }
                    AppAlignment::Left => {
                        let strip_right = app_rects
                            .last()
                            .map(|r| r.x + r.w)
                            .or(task_view_rect.map(|r| r.x + r.w))
                            .unwrap_or(start_rect.x + start_rect.w);
                        let right_limit = right_edge - (8.0 * s).round();
                        let avail = right_limit - (strip_right + guard);
                        if avail >= min_media_w {
                            let w = avail.min(max_media_w);
                            Some(RectF::new((right_limit - w).round(), pad_v, w, tile_h))
                        } else {
                            None
                        }
                    }
                };
                if let Some(m) = candidate {
                    let btn_w = (24.0 * s).round();
                    let btn_h = (m.h - 6.0 * s).max(20.0);
                    let btn_y = (m.y + (m.h - btn_h) * 0.5).round();
                    let btn_gap = (2.0 * s).round();
                    let pad_r = (4.0 * s).round();
                    let next_x = (m.x + m.w - pad_r - btn_w).round();
                    let play_x = (next_x - btn_gap - btn_w).round();
                    let prev_x = (play_x - btn_gap - btn_w).round();
                    media_rect = Some(m);
                    media_prev_rect = Some(RectF::new(prev_x, btn_y, btn_w, btn_h));
                    media_play_rect = Some(RectF::new(play_x, btn_y, btn_w, btn_h));
                    media_next_rect = Some(RectF::new(next_x, btn_y, btn_w, btn_h));
                }
            }
        }

        Self {
            bar_w,
            bar_h,
            scale: s,
            start_rect,
            task_view_rect,
            app_rects,
            media_rect,
            media_prev_rect,
            media_play_rect,
            media_next_rect,
            chevron_rect,
            tray_icon_rects,
            keyboard_rect,
            quick_settings_rect,
            perf_rect,
            clock_rect,
            show_desktop_rect,
        }
    }

    /// Generous click targets: each rect grown by `grow` px on every
    /// side (clamped to the bar). Icons are spaced `gap` apart, so
    /// growing by half the gap makes edge-to-edge clicks land on an
    /// icon instead of falling in the cracks. Start additionally grows
    /// to the very left edge of the bar (user: clicking the left end
    /// of the Windows button must trigger it). Tray/QS/keyboard/clock
    /// get a smaller uniform grow.
    pub fn grown(&self, r: RectF, grow: f32) -> RectF {
        RectF::new(
            (r.x - grow).max(0.0),
            (r.y - grow).max(0.0),
            r.w + grow * 2.0,
            r.h + grow * 2.0,
        )
    }

    /// Full-bar-height version of a button rect: clicks anywhere in the
    /// bar's height (the big empty space above/below each icon) count.
    fn full_height(&self, r: RectF) -> RectF {
        RectF::new(r.x, 0.0, r.w, self.bar_h)
    }

    pub fn hit_test(&self, x: f32, y: f32) -> BarHitTarget {
        let s = self.scale;
        // Half the inter-icon gap, so adjacent grown rects just meet.
        let half_gap = (2.0 * s).round().max(1.0);
        let small = (3.0 * s).round().max(1.0);
        if self.show_desktop_rect.contains(x, y) {
            return BarHitTarget::ShowDesktop;
        }
        if let Some(r) = self.perf_rect {
            if self.full_height(r).contains(x, y) {
                return BarHitTarget::PerfStats;
            }
        }
        if self
            .grown(self.full_height(self.clock_rect), small)
            .contains(x, y)
        {
            return BarHitTarget::Clock;
        }
        if self
            .grown(self.full_height(self.quick_settings_rect), small)
            .contains(x, y)
        {
            return BarHitTarget::QuickSettings;
        }
        if let Some(r) = self.keyboard_rect {
            if self.grown(self.full_height(r), small).contains(x, y) {
                return BarHitTarget::KeyboardLayout;
            }
        }
        for (idx, r) in self.tray_icon_rects.iter().enumerate() {
            if self.grown(self.full_height(*r), small).contains(x, y) {
                return BarHitTarget::TrayIcon(idx);
            }
        }
        if let Some(r) = self.chevron_rect {
            if self.grown(self.full_height(r), small).contains(x, y) {
                return BarHitTarget::TrayChevron;
            }
        }
        // The media pill can sit just left of Start (center alignment):
        // give its buttons and body priority over the Start zone below,
        // otherwise Start's full-height reach would swallow them.
        if let Some(r) = self.media_prev_rect {
            if r.contains(x, y) {
                return BarHitTarget::MediaPrev;
            }
        }
        if let Some(r) = self.media_play_rect {
            if r.contains(x, y) {
                return BarHitTarget::MediaPlayPause;
            }
        }
        if let Some(r) = self.media_next_rect {
            if r.contains(x, y) {
                return BarHitTarget::MediaNext;
            }
        }
        if let Some(r) = self.media_rect {
            if self.full_height(r).contains(x, y) {
                return BarHitTarget::MediaBody;
            }
        }
        // Windows/Start button: generous target reaching the bar's
        // left edge, so a click at the far-left end still lands.
        let start_hit = RectF::new(
            0.0,
            0.0,
            self.start_rect.x + self.start_rect.w + half_gap,
            self.bar_h,
        );
        if start_hit.contains(x, y) {
            return BarHitTarget::Start;
        }
        if let Some(r) = self.task_view_rect {
            if self.grown(self.full_height(r), half_gap).contains(x, y) {
                return BarHitTarget::TaskView;
            }
        }
        for (idx, r) in self.app_rects.iter().enumerate() {
            if self.grown(self.full_height(*r), half_gap).contains(x, y) {
                return BarHitTarget::AppItem(idx);
            }
        }
        BarHitTarget::EmptyBar
    }
}

/// Computes the target slot index when dragging a pinned icon horizontally across `pin_rects`.
pub fn compute_pin_drop_index(cursor_x: f32, pin_rects: &[RectF]) -> usize {
    for (idx, r) in pin_rects.iter().enumerate() {
        let mid = r.x + r.w * 0.5;
        if cursor_x < mid {
            return idx;
        }
    }
    pin_rects.len().saturating_sub(1)
}

/// Returns per-pin X offsets while dragging `drag_src` over `drag_dst` so non-dragged pins slide
/// aside smoothly (`-slot_step` or `+slot_step`, `0.0` for `drag_src` and unaffected pins).
pub fn compute_drag_visual_offsets(
    count: usize,
    drag_src: usize,
    drag_dst: usize,
    slot_step: f32,
) -> Vec<f32> {
    let mut offsets = vec![0.0f32; count];
    if count == 0 || drag_src >= count || drag_dst >= count || drag_src == drag_dst {
        return offsets;
    }
    if drag_src < drag_dst {
        for slot in offsets.iter_mut().take(drag_dst + 1).skip(drag_src + 1) {
            *slot = -slot_step;
        }
    } else {
        for slot in offsets.iter_mut().take(drag_src).skip(drag_dst) {
            *slot = slot_step;
        }
    }
    offsets
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_opts() -> LayoutOptions {
        LayoutOptions {
            alignment: AppAlignment::Center,
            show_task_view: true,
            show_tray_chevron: true,
            show_keyboard_layout: true,
            show_clock_seconds: false,
            has_battery: true,
            promoted_tray_count: 0,
            show_media_player: false,
            show_perf_stats: false,
            media_compact: false,
        }
    }

    #[test]
    fn centered_layout_places_items_and_avoids_tray_overlap() {
        let layout = BarLayout::compute(1920.0, 48.0, 1.0, 8, default_opts());
        assert_eq!(layout.app_rects.len(), 8);
        let chev = layout.chevron_rect.unwrap();
        let last_app = layout.app_rects.last().unwrap();
        assert!(last_app.x + last_app.w < chev.x);

        let start_center_x = layout.start_rect.x + layout.start_rect.w * 0.5;
        let start_center_y = layout.start_rect.y + layout.start_rect.h * 0.5;
        assert_eq!(
            layout.hit_test(start_center_x, start_center_y),
            BarHitTarget::Start
        );

        let clock = layout.clock_rect;
        assert_eq!(
            layout.hit_test(clock.x + 10.0, clock.y + 10.0),
            BarHitTarget::Clock
        );
    }

    #[test]
    fn narrow_bar_clamps_apps_before_tray() {
        let layout = BarLayout::compute(640.0, 48.0, 1.0, 20, default_opts());
        let chev = layout.chevron_rect.unwrap();
        for r in &layout.app_rects {
            assert!(r.x + r.w <= chev.x);
        }
    }

    #[test]
    fn pin_drop_index_tracks_midpoints() {
        let rects = vec![
            RectF::new(100.0, 4.0, 40.0, 40.0),
            RectF::new(144.0, 4.0, 40.0, 40.0),
            RectF::new(188.0, 4.0, 40.0, 40.0),
        ];
        assert_eq!(compute_pin_drop_index(90.0, &rects), 0);
        assert_eq!(compute_pin_drop_index(150.0, &rects), 1);
        assert_eq!(compute_pin_drop_index(250.0, &rects), 2);
    }

    #[test]
    fn left_alignment_starts_at_left_margin_and_hits_tray_controls() {
        let mut opts = default_opts();
        opts.alignment = AppAlignment::Left;
        opts.show_task_view = false;
        let layout = BarLayout::compute(1920.0, 48.0, 1.0, 3, opts);
        assert!(layout.task_view_rect.is_none());
        assert_eq!(layout.start_rect.x, 10.0);

        let qs = layout.quick_settings_rect;
        assert_eq!(
            layout.hit_test(qs.x + 8.0, qs.y + 8.0),
            BarHitTarget::QuickSettings
        );
        let kb = layout.keyboard_rect.unwrap();
        assert_eq!(
            layout.hit_test(kb.x + 8.0, kb.y + 8.0),
            BarHitTarget::KeyboardLayout
        );
        let sd = layout.show_desktop_rect;
        assert_eq!(layout.hit_test(sd.x + 1.0, 10.0), BarHitTarget::ShowDesktop);
        assert_eq!(layout.hit_test(1000.0, 20.0), BarHitTarget::EmptyBar);
    }

    #[test]
    fn click_targets_cover_gaps_and_start_left_edge() {
        let mut opts = default_opts();
        opts.alignment = AppAlignment::Left;
        let layout = BarLayout::compute(1920.0, 48.0, 1.0, 3, opts);
        // Far-left edge of the bar hits Start (user request).
        assert_eq!(layout.hit_test(1.0, 24.0), BarHitTarget::Start);
        assert_eq!(layout.hit_test(0.0, 24.0), BarHitTarget::Start);
        // Click in the gap between Start and the next icon still lands
        // on one of them (grown targets meet at the midpoint).
        let sr = layout.start_rect;
        let gap_x = sr.x + sr.w + 1.0;
        assert!(
            matches!(
                layout.hit_test(gap_x, 24.0),
                BarHitTarget::Start | BarHitTarget::TaskView
            ),
            "gap click at {gap_x} should hit Start or TaskView"
        );
        // Gap between two app icons lands on an app.
        if layout.app_rects.len() >= 2 {
            let a = layout.app_rects[0];
            let gx = a.x + a.w + 1.0;
            assert!(matches!(
                layout.hit_test(gx, 24.0),
                BarHitTarget::AppItem(0) | BarHitTarget::AppItem(1)
            ));
        }
        // Full-bar-height targets: clicking near the top/bottom edge of
        // the bar over an icon (y=1 / y=bar_h-1) still hits that icon.
        let sr2 = layout.start_rect;
        assert_eq!(layout.hit_test(sr2.x + 5.0, 1.0), BarHitTarget::Start);
        assert_eq!(layout.hit_test(sr2.x + 5.0, 47.0), BarHitTarget::Start);
        if let Some(a) = layout.app_rects.first() {
            assert_eq!(layout.hit_test(a.x + 5.0, 2.0), BarHitTarget::AppItem(0));
        }
        // Perf tile is wider now (232 DIP at scale 1).
        let mut popts = default_opts();
        popts.show_perf_stats = true;
        let pl = BarLayout::compute(1920.0, 48.0, 1.0, 0, popts);
        let pr = pl.perf_rect.expect("perf rect");
        assert_eq!(pr.w, 232.0);
    }

    #[test]
    fn computes_non_overlapping_docked_rects_bottom_and_top() {
        let mon = RectI::new(0, 0, 1920, 1080);
        let (bar_b, work_b) = compute_docked_rects(mon, TaskbarPosition::Bottom, 48);
        assert_eq!(bar_b.height(), 48);
        assert_eq!(bar_b.width(), 1920);
        assert_eq!(bar_b.top, 1032);
        assert_eq!(bar_b.bottom, 1080);
        assert_eq!(work_b.bottom, bar_b.top);
        assert_eq!(work_b.height(), 1032);

        let mon2 = RectI::new(-1920, -120, 0, 960);
        let (bar_t, work_t) = compute_docked_rects(mon2, TaskbarPosition::Top, 60);
        assert_eq!(bar_t.height(), 60);
        assert_eq!(bar_t.width(), 1920);
        assert_eq!(bar_t.top, -120);
        assert_eq!(bar_t.bottom, -60);
        assert_eq!(work_t.top, bar_t.bottom);
        assert_eq!(work_t.bottom, 960);
    }

    #[test]
    fn promoted_tray_icons_sit_between_chevron_and_keyboard_and_hit_test() {
        let mut opts = default_opts();
        opts.promoted_tray_count = 3;
        let layout = BarLayout::compute(1920.0, 48.0, 1.0, 10, opts);

        assert_eq!(layout.tray_icon_rects.len(), 3);
        let chev = layout.chevron_rect.unwrap();
        let kb = layout.keyboard_rect.unwrap();
        assert!(chev.x + chev.w < layout.tray_icon_rects[0].x);
        assert!(layout.tray_icon_rects[2].x + layout.tray_icon_rects[2].w < kb.x);
        assert!(layout.tray_icon_rects[0].x < layout.tray_icon_rects[1].x);
        assert!(layout.tray_icon_rects[1].x < layout.tray_icon_rects[2].x);

        let r1 = layout.tray_icon_rects[1];
        assert_eq!(
            layout.hit_test(r1.x + 10.0, r1.y + 10.0),
            BarHitTarget::TrayIcon(1)
        );

        // Narrow bar must not overlap promoted tray icons or chevron.
        let narrow = BarLayout::compute(640.0, 48.0, 1.0, 20, opts);
        let n_chev = narrow.chevron_rect.unwrap();
        for r in &narrow.app_rects {
            assert!(r.x + r.w <= n_chev.x);
        }
    }

    #[test]
    fn drag_visual_offsets_slide_intermediate_pins() {
        assert_eq!(
            compute_drag_visual_offsets(4, 0, 2, 44.0),
            vec![0.0, -44.0, -44.0, 0.0]
        );
        assert_eq!(
            compute_drag_visual_offsets(4, 3, 1, 44.0),
            vec![0.0, 44.0, 44.0, 0.0]
        );
        assert_eq!(
            compute_drag_visual_offsets(4, 2, 2, 44.0),
            vec![0.0, 0.0, 0.0, 0.0]
        );
        assert_eq!(compute_drag_visual_offsets(2, 0, 5, 44.0), vec![0.0, 0.0]);
    }

    #[test]
    fn media_player_flips_side_with_alignment_and_hides_when_narrow() {
        let mut opts = default_opts();
        opts.show_media_player = true;
        opts.alignment = AppAlignment::Center;
        let centered = BarLayout::compute(1920.0, 48.0, 1.0, 6, opts);
        let cm = centered.media_rect.expect("centered media rect");
        assert!(cm.x < centered.start_rect.x);
        assert!(cm.x + cm.w <= centered.start_rect.x);

        let prev = centered.media_prev_rect.unwrap();
        let play = centered.media_play_rect.unwrap();
        let next = centered.media_next_rect.unwrap();
        assert_eq!(
            centered.hit_test(cm.x + 10.0, cm.y + 10.0),
            BarHitTarget::MediaBody
        );
        assert_eq!(
            centered.hit_test(prev.x + 5.0, prev.y + 5.0),
            BarHitTarget::MediaPrev
        );
        assert_eq!(
            centered.hit_test(play.x + 5.0, play.y + 5.0),
            BarHitTarget::MediaPlayPause
        );
        assert_eq!(
            centered.hit_test(next.x + 5.0, next.y + 5.0),
            BarHitTarget::MediaNext
        );

        opts.alignment = AppAlignment::Left;
        let left = BarLayout::compute(1920.0, 48.0, 1.0, 6, opts);
        let lm = left.media_rect.expect("left-aligned media rect");
        let last_app_right = left.app_rects.last().map(|r| r.x + r.w).unwrap();
        let chev = left.chevron_rect.unwrap();
        assert!(lm.x >= last_app_right);
        assert!(lm.x + lm.w <= chev.x);

        let narrow = BarLayout::compute(500.0, 48.0, 1.0, 8, opts);
        assert!(narrow.media_rect.is_none());

        opts.media_compact = true;
        opts.alignment = AppAlignment::Center;
        let c_compact = BarLayout::compute(1920.0, 48.0, 1.0, 6, opts);
        let ccr = c_compact.media_rect.expect("compact centered media button");
        assert_eq!(ccr.w, 40.0);
        assert!(ccr.x < c_compact.start_rect.x);
        assert!(c_compact.media_play_rect.is_none());
        assert_eq!(
            c_compact.hit_test(ccr.x + 10.0, ccr.y + 10.0),
            BarHitTarget::MediaBody
        );

        opts.alignment = AppAlignment::Left;
        let l_compact = BarLayout::compute(1920.0, 48.0, 1.0, 6, opts);
        let lcr = l_compact
            .media_rect
            .expect("compact left-aligned media button");
        assert_eq!(lcr.w, 40.0);
        assert!(lcr.x >= l_compact.app_rects.last().map(|r| r.x + r.w).unwrap());
        assert!(lcr.x + lcr.w <= l_compact.chevron_rect.unwrap().x);
    }
}
