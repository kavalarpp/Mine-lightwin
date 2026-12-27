# Taskbar stats readout + Sleep fix (Dec 24 2026, round 3)

## Taskbar live stats (CPU / RAM / network)
- `sys_info::PerfSampler` (sys_info.rs): CPU% from `GetSystemTimes` deltas
  (kernel includes idle), network up/down from `GetIfTable` summing
  ethernet (ifType 6) + Wi-Fi (71) interfaces that are up, loopback excluded;
  counter resets read as 0. RAM from the existing `GlobalMemoryStatusEx`.
- Sampled once per second on the existing 1s `TIMER_CLOCK_STATUS` →
  `SysCmd::RefreshBarStatus` path in `sys_worker.rs`; stored in
  `SystemStatusSnapshot.perf` (`model::PerfStats`) and mirrored into the
  snapshot memory fields.
- `bar_ui.rs`: `sync_bar_status_from_worker` copies `perf` into `BarState`
  (line-text diff so it only repaints when the displayed values change);
  `paint_bar` draws one centered line in the new `layout.perf_rect`
  (`CPU 12%  RAM 41%  ↓ 1.2 MB/s  ↑ 84 KB/s`, `format_perf_line`/`format_rate`
  in model.rs). Hover tooltip shows exact figures + GB used/total; click
  opens Task Manager. Secondary bars keep `show_perf_stats: false`.
- `layout.rs`: new optional `perf_rect` (172·s wide) left of the quick-settings
  pill; tray icons/keyboard layout shift left of it. New `BarHitTarget::PerfStats`.
- `config.rs`: `show_perf_stats` (default `true`; `#[serde(default = "default_true")]`
  so existing config.toml files gain it). Set `false` to hide.

## Sleep fix (was Hybrid Sleep / hibernate)
Root cause: the old call `powrprof.dll,SetSuspendState 0,1,0` passes
hibernate=false correctly, but on systems with Hybrid Sleep enabled Windows
turns suspend into Hybrid Sleep (RAM + disk copy), which feels like
hibernating — same documented behavior for the rundll32 shortcut.
- New `sys_info::sleep_system_now()`: calls `SetSuspendState(false, false, false)`
  directly (BOOLEAN first arg = false forces suspend, never hibernate),
  falling back to the rundll32 invocation if the API call fails. Same helper
  added to `quicksearch/src/win_util.rs` (`sleep_system_now(hwnd)`), used by
  Start's power menu; quicksearch gained `Win32_System_Power`.
- rust-taskbar's Win+X menu had NO Sleep item (handler for +10 was orphaned):
  added "Sleep" between Lock and Restart, matching Windows order.
- Restart `shutdown.exe /r /t 0` and Shut down `/s /t 0` unchanged — same as
  real Windows.

## Round 2 fixes (Dec 24, after user report: Sleep still hibernated, network frozen, fullscreen didn't hide)

1. **Sleep still hibernated.** `SetSuspendState(false,..)` alone is NOT enough: with Hybrid Sleep enabled (default on many desktops) suspend is upgraded to Hybrid Sleep (writes hiberfil.sys), and with hibernation registered some builds fall back to S4. Documented cure is `powercfg /hibernate off`. New `sleep_system_now()` first reads `HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Power\HiberbootEnabled` (Fast Startup); if OFF it runs elevated `powercfg /hibernate off` (hidden PowerShell `Start-Process -Verb RunAs`), then `SetSuspendState(false,false,false)`. If Fast Startup is ON it leaves hiberfil.sys alone and just suspends. Same helper in quicksearch.
2. **Network stats frozen.** Old `GetIfTable`/`MIB_IFROW` (32-bit `dwInOctets`) wrapped at 4 GB and many adapters report ifType values the filter dropped. Replaced with `GetIfTable2`/`MIB_IF_TABLE2` (`InOctets`/`OutOctets` u64, API-allocated, freed with `FreeMibTable`; `OperStatus.0 == 1` = up; no matching adapter → `valid=false` instead of frozen zeros). Needs `Win32_NetworkManagement_Ndis` (already enabled).
3. **Fullscreen didn't hide in Chrome.** `is_foreground_fullscreen_on_monitor` returned false for ANY `IsZoomed` window (anti-maximized guard), but Chrome F11/video-fullscreen is borderless AND keeps WS_MAXIMIZE. Fix in `appbar.rs`: read `GWL_STYLE` (`GetWindowLongPtrW`); maximized+captioned = normal window → keep bar; maximized+borderless (no `WS_CAPTION|WS_THICKFRAME`) covering the monitor → fullscreen → lower bar.

Build hashes round 2: rust-taskbar `b693105f…ad2` (3,245,056 B), quicksearch `a4be393f…34fa2b` (2,523,136 B).

## Round 3 fixes (Dec 24, user: Sleep still hibernates, meter clipped in screenshot, tray icons beside language, calendar MM/DD/YYYY)

1. **Sleep via cmd/run** (user-requested approach): `sleep_system_now()` now launches `cmd.exe /c rundll32.exe powrprof.dll,SetSuspendState 0,1,0` (via ShellExecute) in both rust-taskbar and quicksearch, after the Fast-Startup-gated elevated `powercfg /hibernate off`. Direct `SetSuspendState` imports removed.
2. **Meter clipping:** screenshot showed `…U 9% RAM 72% ↓1.2 KB/s ↑599 B` overflowing its 172·s tile. `format_perf_line` compacted to single-space labels (`CPU 12% RAM 41% ↓… ↑…`) and tile widened to 205·s.
3. **Tray icons beside language:** right-side order is now clock ← QS ← perf ← keyboard(ENG) ← promoted tray icons ← chevron. Promoted icons come from the chevron overflow menu's "Show in taskbar"/"Move to overflow" toggles (`TrayPrefs.set_promoted`, saved to tray_prefs.json) — already existed, now positioned next to ENG when `show_keyboard_layout` is on.
4. **Calendar/clock date:** `format_short_date` hardcoded `{month}/{day}/{year}`. Now uses `GetDateFormatW(LOCALE_USER_DEFAULT, DATE_SHORTDATE)` (rust-taskbar gained `Win32_Globalization`; flags are `u32`, buffer arg is `Option<&mut [u16]>` in windows 0.58), ISO `YYYY-MM-DD` fallback.

Hashes round 3: rust-taskbar `7ae307f6…c5c5` (3,245,568 B), quicksearch `a89e20ba…f7a0` (2,523,136 B).

## Round 4 fixes (Dec 24, user: ENG beside Wi-Fi not inside it, Sleep still broken, drag tray icons to pin)

1. **ENG beside Wi-Fi:** layout order is now [clock][QS pill][ENG keyboard][perf][promoted tray][chevron]. `keyboard_rect` is anchored `quick_settings_rect.x - tray_gap - kb_w` (its own tile left of the pill); perf anchors on whichever is further left; `max_strip_right` uses `min(perf.x, kb.x)`.
2. **Sleep root cause found:** previous `hibernate_off_wait` didn't exist — the powershell `Start-Process ... -Verb RunAs` was fire-and-forget (no `-Wait`), then `shell_open(cmd /c rundll32 SetSuspendState...)` fired immediately, racing UAC, and the unregister was skipped entirely when Fast Startup was ON. Fix: detached thread, always `powercfg /hibernate off` with `-Wait`, poll `HiberbootEnabled` up to 20×300ms, then cmd rundll32. Both crates; quicksearch passes HWND via `hwnd.0 as usize` (HWND not Send).
3. **Drag-to-pin tray icons:** `FlyoutState` gained `tray_drag: Option<(TrayAppEntry, f32, f32)>` + `tray_drag_pos`. In TrayOverflow, `WM_LBUTTONDOWN` on `ActivateTrayApp` now defers (records grab point, `SetCapture`) instead of executing; `WM_MOUSEMOVE` past 6px sets drag pos + repaints a ghost icon (own begin/end draw pass after main paint; footer hint "Drag an icon down to the taskbar to pin it"); `WM_LBUTTONUP` with no drag pos = plain click → activate as before; with drag pos → screen-coord test `GetCursorPos` inside `GetWindowRect(bar_hwnd)` → `pin_tray_entry()` (set_promoted(true) + save_tray_prefs + `CMD_TRAY_PREFS_CHANGED` + `on_flyout_tray_updated()`, same flow as right-click Pin) + hide, else cancel. `hide_flyout` clears drag state. Double-click path untouched.

Hashes round 4: rust-taskbar `747f9a66…5700` (3,249,664 B), quicksearch `a741b440…1744a` (2,524,160 B).

## Round 5: Sleep button runs the working sleep.bat (Dec 24)

User tested standalone .bats: v1 (hidden PowerShell `Start-Process -Verb RunAs` then immediate rundll32) opened+closed doing nothing; **v2 worked** — it relaunches ITSELF elevated (`net session` check → `Start-Process -FilePath '%~f0' -Verb RunAs`), then in that same elevated cmd runs `powercfg /hibernate off` (sequenced, waits), then `rundll32.exe powrprof.dll,SetSuspendState 0,1,0`. Root cause of v1/button failures: elevated child was fire-and-forget and the parent exited/slept before UAC+powercfg completed.

Fix: `sleep_system_now()` in both crates now embeds the exact v2 core logic as `EMBEDDED_SLEEP_BAT` (363-byte CRLF string), writes `%TEMP%\winlite-sleep.bat` on a spawned thread, launches via `cmd.exe /c "<path>"`. Dead `fast_startup_enabled()`/`hibernate_off_wait()` removed from both. Standalone `sleep.bat` (v2, with logging+pause) and `sleep-ps.bat` kept in `download/`.

Hashes round 5: rust-taskbar `137ee17d…a2c7` (3,248,128 B), quicksearch `2ecdae82…ea56` (2,522,624 B). Binaries string-verified to contain `winlite-sleep.bat`, `powercfg /hibernate off`, `SetSuspendState 0,1,0`, `Start-Process -FilePath`.

## Round 6: frameless multi-window hover preview, + New removed (Dec 24)

User screenshot: `WindowGroup` hover preview had triple framing (outer `draw_liquid_glass_panel` + header with app name + per-window `draw_glass_card` + grey `inset_col` box around the DWM thumbnail) and a dead "+ New" button (`LaunchGroupNew` did shebang-launch pinned/first-window exe via `launch_app`, appeared to do nothing for WinRAR). Also only a 4-col × 2-row grid and preview never resized if window count changed while hovering (`same_key` early-return).

Redesign in `flyouts.rs`:
- `window_group_size_dip`: single row, `WG_VISIBLE=4` cards (188×106 thumb + 22 title, pad/gap 10 DIP), no header height.
- Paint: `WindowGroup` skips the liquid-glass panel; one flat `fill_rounded_rect` (flyout_top @0.82 alpha, r=14s). Thumbnails drawn directly (no card, no inset box); hover = soft `flyout_card_hover` wash; active window = thin accent ring @0.55; title centered under thumb; close × only tinted on hover. Minimized fallback icon kept.
- Multi-window: all windows enumerated (was `.take(8)` grid); row clipped to viewport, horizontal scroll via existing `anim.scroll_y`/`scroll_max` infra + wheel branch for `WindowGroup` (64·s/notch), "scroll ↔" hint when overflow. `show_hover_preview` resets scroll and now re-sizes/repositions if count changed (size-match guard on same-key path).
- Removed `+ New` button, `FlyoutAction::LaunchGroupNew` variant + handler (also fixes unused-`cfg` warning in `execute_flyout_action`).

Hash round 6: rust-taskbar `d1579601…a67` (3,247,616 B); binary verified free of "+ New" string. Quicksearch/explorer unchanged.

## Round 7: bigger perf numbers, shorter media pill, wider click targets (Dec 24)

User: perf text too small; music player too long; Start/icon click range too small (screenshot shows Start tile + Task View/Monitor icons with dead gaps between).

- **Perf numbers:** font 10·s → 12.5·s in `bar_ui.rs` paint, auto-fit via `measure_text_width` (shrinks only if needed, floor 9·s); tile `perf_w` 205·s → 232·s in `layout.rs`.
- **Media player shorter:** `max_media_w` 248·s → 190·s, `min_media_w` 140·s → 120·s (both alignments; compact mode unchanged).
- **Click targets:** `BarLayout::grown(rect, grow)` + `hit_test` now grows rects — Start hit extends to bar left edge (`x=0` → `start.x+start.w+half_gap`, full height ±half_gap) so far-left clicks land; app icons + Task View grow by `half_gap = round(2·s)` (half the 4·s inter-icon gap, so grown rects meet edge-to-edge); tray icons/chevron/keyboard/QS/clock grow by `small = round(3·s)`. Visuals untouched (paint still uses raw rects). Added layout test `click_targets_cover_gaps_and_start_left_edge`.

Hash round 7: rust-taskbar `5bcf21a5…478a` (3,248,128 B). Quicksearch/explorer unchanged.

## Round 8: full-height clicks, stable order, minimized previews, smooth drag, drop-to-pin (Dec 24)

User: huge dead space below icons; new app opens on the left/wrong end and icons change position on every click; some previews say "Minimized"; drag reorder works but is jerky; dragging an app onto the taskbar should pin it.

- **Full-height click targets** (`layout.rs`): `full_height(rect)` stretches every hit rect to `y=0, h=bar_h` (Start/TaskView/apps/tray/chevron/keyboard/QS/clock + perf + media body). Grown horizontal margins from round 7 kept. Media buttons/body now checked BEFORE the Start zone in `hit_test` (a unit test caught Start's full-height reach swallowing the media pill that sits left of Start in center alignment). Added full-height test assertions.
- **Stable icon order** (`bar_ui.rs`): root cause — `merge_pins_and_windows` ordered unpinned apps by `EnumWindows` z-order, so clicking/focusing an app moved it. New `BarState.app_order` (first-seen keys appended in `recompute_items_and_layout`); the unpinned tail is stable-sorted by that order (`usize::MAX` fallback). Pinned apps keep pin order at the left; new apps append at the right. Secondary bars still call `merge_pins_and_windows` directly (known limitation).
- **Minimized previews** (`flyouts.rs`): both the `WindowGroup` hover preview and the AltTab card now call `update_alt_tab_thumbnail` for minimized windows too; icon + "Minimized" text remains only as a real fallback when DWM registration/query fails.
- **Smooth drag** (`bar_ui.rs`): new `TIMER_DRAG_ANIM` (16 ms) lerps `drag_anim_offsets` toward `compute_drag_visual_offsets` targets (factor 0.35, snap within 0.4 px); paint uses the animated offsets; mouse capture already held (`SetCapture` on `WM_LBUTTONDOWN`); timer started on first drag move, state cleared on `WM_LBUTTONUP`.
- **Drag running apps + drop-to-pin** (`bar_ui.rs`): `drag_armed(g, idx)` allows dragging pinned AND running apps. Drop logic: pinned → reorder pin (target clamped into pin range); running unpinned → build a `PinnedApp` from the window's relaunch info and insert at the drop index so the order sticks. New `WM_DROPFILES` handler on primary + secondary bars (`DragAcceptFiles(hwnd, BOOL(1))` at creation, `DragQueryFileW`/`DragQueryPoint`/`DragFinish`), reusing `pins_from_paths` via the new `pin_paths_at(paths, at)` helper (also now used by the Explorer `WM_COPYDATA` pin request). Drop index from `compute_pin_drop_index(drop_x, pin_rects)`.

All 63 rust-taskbar unit tests pass (incl. the new full-height assertions and the fixed media test). Hash round 8: rust-taskbar `ffc41eb2…3ee` (3,258,368 B). Quicksearch/explorer unchanged.

## Round 9: truly frameless preview + always-visible close X (Dec 24)

User screenshot: preview still shows a dark panel around the thumbnail ("not frameless"), and the close ✕ blends/disappears into the thumbnail.

Root causes found:
- The ✕ was drawn (faint grey, no backing) over the thumbnail's top-right corner. Windows composites DWM thumbnails **on top of** the destination window's own drawing, so anything painted over the thumbnail rect can be covered by the live picture or blend into its pixels.
- The leftover "frame" was not the (already removed) painted panel — it was the flyout **window's system backdrop** (acrylic/mica) applied in `show_hover_preview` via `apply_acrylic_backdrop(hwnd, palette.mode, palette.backdrop, true, ...)`, which blurs behind the whole window rect.

Fixes (`flyouts.rs`):
- Removed the painted preview panel entirely (paint nothing for `WindowGroup`).
- `show_hover_preview` now applies `BackdropKind::None` + no corner rounding → the window is fully transparent; only thumbnails + shadow + title row are ever drawn.
- Soft drop shadow painted under each thumbnail slot before the DWM thumbnails are placed (dark 0.30 alpha in dark mode, 0.16 in light), so floating previews lift off any background.
- Close ✕ moved out of the picture into the title row below the thumbnail (`WG_TITLE_H_DIP` 22 → 26): solid dark plate (28,28,32 @0.92 dark / 52,52,58 @0.92 light; `pal.danger` on hover) with a white ✕ — always readable. Title text width reduced by the button.
- Same guaranteed-visible plate treatment for the AltTab card ✕ (only shown on hover/selection there).

Hash round 9: rust-taskbar `3f5770b5…e81` (3,258,880 B). Quicksearch/explorer unchanged.

## Round 10: Settings exe was never shipped + iOS 18 glass themes (Dec 24)

User: "Win-lite settings does now show up. I want a glass style theme with dark and light modes like iOS 18."

**Settings root cause:** `win-lite-settings.exe` was never built or delivered — `download/` and `winlite-all-fixes.zip` contained only 3 exes. Every launch site silently no-ops when the sibling exe is missing (quicksearch Start menu, taskbar Win+X "Win-Lite Settings", Explorer settings button check `path.exists()` first). Fix: build the crate and ship it as the 4th exe. Upstream `scripts/build_all.sh` builds 4 bins — README now says replace all FOUR.

**iOS 18 glass themes:** two new `ThemePreset` variants — `Ios18GlassLight` (id `ios18_glass_light`, forced Light) and `Ios18GlassDark` (id `ios18_glass_dark`, forced Dark) — matching how iOS Appearance works: pick Light or Dark, it stays. Both: Acrylic backdrop, squircles, iOS system blue accent (`#0A84FF` dark / `#007AFF` light, deep `#0060DF`/`#0066CC`), iOS red `#FF453A`/`#FF3B30`, green `#30D158`, orange `#FF9F0A`, neutral greys (`#1C1C1E`/`#2C2C2E` dark, `#F2F2F7` light), strong specular rims (`rim_top` 0.62 dark / 0.95 light). Wired into: core `theme.rs` (enum/ALL/parse/as_str/label/meta + `dwm_window_config` arms), `popup_menu.rs`, settings `palette.rs`, taskbar `theme.rs` (accent + palette arms; `ALL.len()` asserts 8→10 in all four crates), QS/Explorer `theme.rs` (`ios18_glass_dark/light` fns cloned from `vision_frosted_glass` arms with iOS value tweaks), and the taskbar quick-settings theme-toggle guard in `flyouts.rs` (iOS presets no longer overwritten when toggling Windows light/dark). Themes pages iterate `ThemePreset::ALL`, so the new entries appear automatically.

Verified: all unit tests pass on Linux (core 23, taskbar 63, QS 62, explorer 37, settings 9); four exes cross-compiled, PE `MZ`/`0x8664` checked, iOS strings present in binaries; zip entries byte-match `download/`. Not run on real Windows (no Windows here).

Hashes round 10: taskbar `5b89a4dd…9509` (3,262,464 B), quicksearch `166df2d6…64bdb9` (2,526,720 B), explorer `d87d9238…4e966` (2,132,992 B), settings `584c2021…de5c8a` (3,487,232 B, NEW).

## Round 11: preview leftover frame after close + Explorer caret (Dec 24)

User screenshot: multi-window hover preview (2 Explorer windows) — after closing one via the ✕, the closed window's background/shadow slot "remains while the file closes". Also: "in Explorer there is no text indicator and it is not clear which part of a word is changing — both in search and address bar".

**Preview leftover (taskbar `flyouts.rs`):** root cause — `FlyoutAction::CloseWindow` removed the closed window from state lists and closed it, but (a) never unregistered its DWM thumbnail, so DWM kept compositing the destroyed window's last frame in that slot, and (b) never resized/repositioned the still-open hover preview, so the empty slot + its painted soft shadow stayed painted. The next regular repaint/`retain_alt_tab_thumbnails` would eventually clean it, hence "remains while it closes". Fix:
- New `forget_alt_tab_thumbnail(src)` unregisters the DWM handle; called BEFORE `window_tracker::close_window`.
- After the close, if the visible preview is a `WindowGroup` with windows remaining, re-run `show_hover_preview` with the remaining items anchored at the old preview centre → the window resizes/recentres immediately (existing size-match guard handles the last remaining slot case; `clear_alt_tab_thumbnails` at the start of the non-same-key path drops stale handles). Closing the last window hides the preview entirely (existing path).

**Explorer caret (`rust-explorer/src/ui.rs`):** the painter drew `format!("{}|", edit_buf)` — a faint pipe always at the end — in address bar, search box, inline rename (all 3 branches) and sidebar rename. The real `edit_cursor` existed in state (arrows/Home/End/typing all used it) but was never copied into `PaintSnapshot`. Fix:
- `PaintSnapshot.edit_cursor` added and populated.
- `display_with_caret()` inserts a solid `█` block at the real cursor char index (hidden while select-all, which already shows the highlight block; hidden in the off phase of the blink).
- `blink_on()` (530 ms) + `TIMER_CARET_BLINK` (9002) synced in `paint_explorer_d2d` via `sync_caret_timer()` — timer only runs while editing without select-all, so idle Explorer pays nothing.
- (An earlier `edit_caret_x` measurer helper was added then left unused — dead code, remove if touching this area; compiler-clean but should be pruned.)

Verified: Explorer 62 + taskbar 63 unit tests pass on Linux; both exes cross-compiled, PE `MZ`/`0x8664` checked; zip entries byte-match `download/`. Not run on real Windows.

Hashes round 11: taskbar `3f2b2d47…a749` (3,264,000 B), explorer `481bbc4d…c675` (2,134,016 B). Quicksearch/settings unchanged from round 10.

## Round 12: Explorer caret redesigned — slim bar between characters (Dec 24)

User: "Design a better looking cursor design for explorer. I want it to be between characters."

Round 11's caret was a solid block glyph (`█` U+2588) inserted into the text string at the cursor index — it covered the character after the insertion point and shifted all following text sideways when blinking. Replaced with a proper drawn caret in `rust-explorer/src/ui.rs`:

- New `draw_edit_text_with_caret(...)`: draws the plain buffer text first, then (when the blink is on and nothing is select-all) measures the width of the text before the cursor with `measure_text_width` and draws the caret at that exact X — i.e. precisely between the neighbouring characters.
- Caret look: slim rounded vertical bar, 1.8px·scale wide (min 1.2), height = font size ×1.25 capped at 72% of the field height and vertically centred, in the accent colour, with a soft accent glow halo (28% alpha rounded rect) behind it. No text shifting, nothing covered.
- Applied at all previous `display_with_caret` sites: address bar, search box, sidebar rename, and all three `draw_inline_rename_box` branches (plain / locked-extension / locked-stem — caret X measured inside the editable sub-rect in the locked cases). `display_with_caret` and the still-unused `edit_caret_x` helper from round 11 are gone.
- Blink behaviour unchanged: 530ms `TIMER_CARET_BLINK`, only while editing without select-all.

Verified: Explorer 62 unit tests pass; exe cross-compiled, PE `MZ`/`0x8664` checked, source free of U+2588; zip entries byte-match `download/`. Not run on real Windows.

Hash round 12: explorer `26a2c903…c9a` (2,134,016 B). Taskbar/quicksearch/settings unchanged from rounds 10–11.

## Round 13: themes, custom text colours, caption bar (Dec 24)

- Core `CustomThemeConfig` gained `text_hex`, `muted_hex`, `auto_fix_text` persisted in `custom_theme.json`; old files load with defaults. Contrast helpers `contrast_ratio` / `ensure_readable_on` / `resolved_text_on` / `resolved_muted_on` / `auto_fix` keep text at WCAG-style thresholds (4.5 strong, 3.0 muted) when auto-fix is on; turning it off uses the exact user colours.
- Custom text/muted colours threaded into taskbar, QuickSearch, Explorer, Settings palette, and popup menus.
- New presets: GruvboxDark (`gruvbox_dark`), RosePine (`rose_pine`), SolarizedLight (`solarized_light`); total presets 13. Palettes added in all apps; `ALL.len()` asserts updated.
- `dwm_window_config` now assigns a fitting caption colour for every preset (Default/Vision by mode, Catppuccin/Tokyo/iOS light, new three, Custom always from base). Settings uses `apply_acrylic_glass_with_caption` (caption 35 + text 36) on create and every `sync_window_theme`, so the grey clashing upper bar follows the theme. Explorer already applied caption colours.
- Settings Theme Creator: Text Color + Muted Text Color swatch rows, Auto-Fix toggle, Auto-Fix button; SetCustomBase refreshes default text colours in auto-fix mode.
- Tests: core 23, QS 62, Explorer 62, taskbar 63, settings lib 9 pass on Linux. All 4 exes cross-compiled (zigbuild, x86_64-pc-windows-gnu), PE MZ/0x8664 checked, zip byte-match verified. Not run on real Windows.

Hashes round 13: taskbar `15a8be32...`, quicksearch `ecfd5fd3...`, explorer `1da1aee0...`, settings `cb8e0731...`.

## Round 14: big centred synced preview (Dec 24)

- New second window `RustTaskbarBigPreviewClass` (`big_hwnd`/`big_renderer`/`big_zones`/`big_highlight_hwnd` in `FlyoutState`, created hidden in `create_flyout_window`, WS_EX_TOPMOST|TOOLWINDOW|NOACTIVATE). Shown by `show_big_preview()` whenever a `WindowGroup` with 2+ windows is visible — on hover (`show_hover_preview`, incl. same-key fast path), on sticky left-click (`promote_hover_preview_to_sticky` and `toggle_flyout(WindowGroup)`), and on close-refresh. Centred on the monitor work area of `anchor_bar_rect`; cards shrink to fit narrow monitors (`big_preview_size_dip`, cap 360 DIP wide each).
- Paint: glass panel + soft shadows, large DWM thumbnails, title + solid X plate under each; highlighted card gets outer accent glow + thick ring drawn OUTSIDE the thumb slot (DWM composites thumbs on top, so rings over the picture would be covered). Small preview gets the same outside ring for the highlighted window.
- Sync: small-preview `WM_MOUSEMOVE` sets `big_highlight_hwnd` from the hovered Focus/Close zone and invalidates the big window; big-window hover does the reverse. Clicking either focuses; X closes with thumbnail forgotten (all destinations) BEFORE close, both previews resize (sticky preserved via re-promote).
- Thumbnail registry generalised to `(dest_hwnd, src_hwnd, hthumb)` — one handle per destination (small + big each register separately; `forget_` clears all dests, `retain_thumbnails_for_dest` prunes per window). Upscaling now allowed in `update_alt_tab_thumbnail` (needed for big slots).
- Lifecycle: `hide_flyout` hides big + unregisters its thumbs; mouse-hook LL proc treats big rect as inside (no outside-click hide); `is_cursor_in_flyout_or_bridge` keeps hover preview while cursor is over the big preview; `toggle_flyout` hides big for non-WindowGroup kinds and forces frameless backdrop for WindowGroup sticky too. Single-window apps unchanged (no previews, click activates).
- Tests: host `cargo test -p rust-taskbar` 63 lib tests pass (bin tests incl. 3 new `big_preview_*` sizing tests are `#[cfg(windows)]`-gated, run only on Windows). Cross-built `rust-taskbar.exe` only (no shared-core changes), PE MZ/0x8664 checked, zip byte-match verified. Not run on real Windows.

Hash round 14: taskbar `c3be98de...` (3,277,824 B); others unchanged from round 13.

## Round 15: "explorer.exe - Class not registered" when opening Settings (Dec 24)

- Cause: Win-Lite handed virtual/UWP launches to a fresh `explorer.exe` process: quicksearch `launch_entry` `EntryKind::UwpApp` ran `explorer.exe shell:AppsFolder\<AUMID>` (this is what the Settings app entry from AppsFolder hits), and rust-explorer spawned `explorer.exe <target>` for `is_virtual_shell_path` targets (`ms-settings:`, `shell:`, `::{CLSID}`, `.cpl`) in both `main.rs` (first argument) and `ui.rs` (`WM_COPYDATA` `COPYDATA_OPEN_PATH`). On Win11 when the stock Explorer is not the active shell, that explorer.exe invocation shows "Class not registered".
- quicksearch: new `activate_aumid()` (COM `IApplicationActivationManager::ActivateApplication`, CLSID `ApplicationActivationManager`, `CLSCTX_LOCAL_SERVER`, `AO_NONE`; `CoInitializeEx`/`CoUninitialize` guarded) and `launch_uwp_app()` (1. AUMID activation, 2. `ShellExecuteW("shell:AppsFolder\<AUMID>")` through the running shell, 3. legacy `explorer.exe` spawn only if both fail). `EntryKind::UwpApp` now calls `launch_uwp_app`; `shell_execute` split into `shell_execute_code` (returns ShellExecuteW value) + `shell_execute`. New pure `quicksearch::model::apps_folder_aumid()` strips `shell:AppsFolder\` prefixes (unit test `aumid_targets_are_normalised`).
- rust-explorer: new `fs_win::open_virtual_shell_path()` uses `ShellExecuteW("open", target)` directly, `control.exe "<cpl>"` for `.cpl` if that fails, and `explorer.exe` only as last resort. Both call sites (`main.rs` initial virtual target, `ui.rs` COPYDATA open) use it. `model.rs` doc comment updated.
- Verified: host `cargo test -p quicksearch -p rust-explorer` green (38 + 62 tests), windows-target `cargo check` clean, release cross-builds of quicksearch.exe + rust-explorer.exe OK, PE MZ/0x8664 checked, activation CLSID present in quicksearch.exe, zip byte-match verified. Not run on real Windows.

Hashes round 15: quicksearch `9173b3c5...` (2,533,888 B), rust-explorer `365aa557...` (2,139,648 B); taskbar/settings unchanged from round 14 (`c3be98de...`, `cb8e0731...`).

## Round 16: apps hidden under the bar after explorer.exe restart (Dec 24)

- Symptom (screenshot): Telegram maximized, but its bottom chat/input area is underneath the Win-Lite bar after restarting explorer.exe; only a manual resize fixes it.
- Cause: with `hide_native_taskbar=true` (default), Win-Lite reserves its strip via `SPI_SETWORKAREA`. Restarting Explorer resets the work area to the full monitor; the existing `TaskbarCreated` handler re-docks (re-running `SPI_SETWORKAREA`) but Explorer's own reset can land AFTER that, and nothing re-checked afterwards. The bar window itself stayed correctly placed (the 5s guardian only compared the BAR rect), so the strip loss was invisible to it. Additionally, `SPI_SETWORKAREA` alone does not move already-maximized windows — they keep their old full-height rect.
- Fix (`appbar.rs`): `AppBarRegistration` now records `reserved_workareas` (monitor rect -> owned work rect) in `dock_on_monitor` (both the `SPI_SETWORKAREA` path and the successful `ABM_SETPOS` path) and `reserve_secondary_monitor_workarea`; auto-hide records "no reservation" for that monitor. New `heal_workareas(&monitors)`: cheap no-op when intact; re-asserts any reservation whose live `rcWork` differs via `SPI_SETWORKAREA`, drops reservations for vanished monitors; `unregister()` clears the list.
- Fix (`bar_ui.rs`): (1) after every `dock_bar_to_primary_monitor`, background retries at 0/300/1000/2500 ms heal + `refit_maximized_windows`; (2) the 5s `TIMER_GUARDIAN` tick heals before the existing drift check (skipped while auto-hide sliding, as the existing redock was). `refit_maximized_windows` nudges visible maximized, non-minimized app windows (`SWP_NOACTIVATE|SWP_NOZORDER|SWP_FRAMECHANGED`, no activation) to their monitor's work rect only when they don't already fit it; own-PID windows are already excluded by `enumerate_taskbar_windows`.
- Verified: host `cargo test -p rust-taskbar` 63 pass, windows-target `cargo check` clean, release cross-build OK (2m15s), PE MZ/0x8664 checked, zip byte-match verified. Not run on real Windows.

Hashes round 16: taskbar `a7cd8677...` (3,284,992 B); quicksearch/rust-explorer/settings unchanged from round 15 (`9173b3c5...`, `365aa557...`, `cb8e0731...`).

## Round 17: round 16 auto-fit removed (windows vanishing) (Dec 24)

- User report: instead of auto-fitting, apps "just disappear" (blank/white sliver), now in other apps too.
- Root causes in round 16: (1) `dock_on_monitor`'s successful `ABM_SETPOS` path recorded `abd.rc` — the BAR rect (~48px tall strip at the screen edge) — as the reserved WORK rect. `heal_workareas` then `SPI_SETWORKAREA`d that thin bar strip as the entire work area, so every maximized window was confined to a ~48px sliver at the bottom (the white band in the screenshot). The default `hide_native` path was unaffected (it correctly recorded the complementary work rect); non-hide-native/AppBar path was broken. (2) Direct `SetWindowPos` on other apps' maximized windows is unsafe regardless.
- Fix: `refit_maximized_windows` DELETED (definition + both call sites + now-unused imports `IsZoomed`/`SWP_FRAMECHANGED`); `ABM_SETPOS` success path now records `work_rc` (monitor minus bar) like every other path; `heal_workareas` remains (re-assert only via `SPI_SETWORKAREA`, never moves windows), still invoked after docking (0/300/1000/2500 ms) and in the 5s guardian. Known residual cosmetic: a window maximized BEFORE an explorer restart may stay under the bar until Windows next moves it (restore/maximize fixes it) — accepted trade-off vs. breaking windows.
- Verified: host tests pass, windows `cargo check` clean, release cross-build OK, PE checked, zip byte-match verified. Not run on real Windows.

Hashes round 17: taskbar `80749e1c...` (3,283,968 B); others unchanged from round 15.

## Round 18: the taskbar itself disappears (stuck fullscreen-lowered) (Dec 24)

- User clarified: "when i said disappear i meant taskbar itself disappears. it is not fixed" (their screenshots show app windows fine; the bottom area where the bar should be is empty/desktop).
- Root cause: `fullscreen_lowered` is only cleared in `check_fullscreen_state` (WinEvent-driven) or `dock_bar_to_primary_monitor`. Around an explorer.exe restart the foreground/fullscreen event sequence can leave `is_foreground_fullscreen` evaluated true (stale D3D-fullscreen QUNS state / foreground churn) with NO matching false transition processed afterwards; the bar is `SW_HIDE`n + sent to `HWND_BOTTOM`. Worse, `TIMER_GUARDIAN` early-returned when `fullscreen_lowered` ("skip while gaming") and its drift-check required `IsWindowVisible`, so a stuck-lowered bar was never recovered — it stayed gone until Win-Lite restart (dock at startup clears it) or a lucky event.
- Fix (`bar_ui.rs`): new `unlower_bar_if_not_fullscreen(hwnd)` — if nothing is fullscreen now (and not peeking-native/native-hide-suppressed), clears `fullscreen_lowered`/`deferred_redock` (+ auto-hide slide state), then re-docks or re-shows at `HWND_TOPMOST`; also re-promotes a not-lowered bar that somehow ended hidden/bottom. Called (a) from the guardian's lowered-skip branch (still skips the heavy scans while truly fullscreen), (b) from the guardian when the bar is invisible and not legitimately auto-hidden, (c) on every `TaskbarCreated` after docking. Genuine fullscreen (games/F11) still lowers via the event path; auto-hide slide logic untouched.
- Note: secondary bars share the event path but are destroyed/recreated by `sync_secondary_bars` on TaskbarCreated (visible unless fullscreen at creation), so no stuck-lowered secondary state persists across restarts.
- Verified: host `cargo test -p rust-taskbar` pass, windows `cargo check` clean, release cross-build OK, PE MZ/0x8664 checked, zip byte-match verified. Not run on real Windows.

Hashes round 18: taskbar `d529fdf7...` (3,284,992 B); others unchanged from round 15.

## Round 19: maximized apps cover bar + crash storm (Dec 24)

- User: bar-vanish fixed, but "apps maximize and taskbar disappears... it also crashes a lot since the change i ask about this problem" (i.e. since rounds 16-18).
- Fault 1 (apps over bar): `is_foreground_fullscreen_on_monitor` returned true on `SHQueryUserNotificationState() == QUNS_RUNNING_D3D_FULL_SCREEN|QUNS_APP`. QUNS_APP is a loose "app presenting/running" state also reported for ordinary maximized desktop apps; with `auto_hide_on_fullscreen=true` (default), `check_fullscreen_state` then SW_HIDE'd the bar. Fix: QUNS_APP no longer triggers anything (exclusive D3D still caught geometrically); additionally ANY framed window (WS_CAPTION|WS_THICKFRAME) is never fullscreen — geometry (DWM frame covering the monitor) only counts for borderless windows (F11, borderless games).
- Fault 2 (crash/thrash storm): `heal_workareas` (round 16/17) compared live vs desired work rect EXACTLY. Windows reports one shared work area for adjacent-monitor spans and other apps can own strips, so exact match often never holds \u2192 `SPI_SETWORKAREA` re-asserted every guardian tick (5s) + post-dock retries (0/300/1000/2500ms), each broadcasting WM_SETTINGCHANGE to all top-level windows; maximized apps re-fit on receipt \u2192 thrashing/moving windows and plausibly the crash storm. Fix: strip-aware heal — only act when our own edge inset is gone (live inset < wanted inset on bottom/top), and never re-assert the same (monitor, desired) value twice (`last_healed_workarea`). True Explorer-restart steals still heal once via the post-dock retries.
- Crash diagnostics: ask user for `%LOCALAPPDATA%\\rust-taskbar\\last_panic.log` (panic hook in main.rs writes it) if crashes persist — no Windows machine here to reproduce.
- Verified: host `cargo test -p rust-taskbar` pass, windows `cargo check` clean, release cross-build OK, PE MZ/0x8664, zip byte-match verified. Not run on real Windows.

Hashes round 19: taskbar `e65cafe1...` (3,284,992 B); others unchanged from round 15.

## Round 20: work-area backoff + topmost Z-order + bar_debug.log (Dec 24)

- User reported: "Apps still cover the bar" after round 19.
- Fixes (`appbar.rs`, `bar_ui.rs`):
  1. `heal_workareas`: replaced one-shot `last_healed_workarea` (which gave up permanently after a single Explorer reset) with `last_heal_attempt: Option<(RECT, RECT, Instant, u8)>` — clears when live work area equals wanted or strip is intact; retries with a 10s cooldown capped at 4 consecutive attempts so it recovers without WM_SETTINGCHANGE thrashing. Also clears on `record_reserved_workarea`.
  2. Z-order recovery: `unlower_bar_if_not_fullscreen` and `TIMER_GUARDIAN` now check `GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TOPMOST` and re-assert `HWND_TOPMOST` if lost even when the bar is visible and at the right rect.
  3. Overwrite-only tiny diagnostic log `%LOCALAPPDATA%\rust-taskbar\bar_debug.log` written on `dock_bar_to_primary_monitor`, `heal_workareas` heal, and `is_foreground_fullscreen_on_monitor` returning true (`cls`, `style`, `zoomed`, `rc`, `mon`, `work`, `hide_native`, `auto_hide`, `auto_hide_fs`).
- Verified: host `cargo test -p rust-taskbar` pass, windows `cargo check` clean, release cross-build OK, PE MZ/0x8664 checked, zip byte-match verified. Not run on real Windows.

Hashes round 20: taskbar `368de151...` (3,288,064 B); others unchanged from round 15.

## Round 21: Rust Explorer Persian rename crash + slow-click rename (Dec 26)

- User reports: Rust Explorer crashes renaming a file in Persian (fine in English); slow second click on a file name should rename like Windows, currently unsupported.
- Crash root cause (`rust-explorer/src/model.rs`, `finalize_rename_name`): `trimmed[trimmed.len() - ext.len()..]` byte-sliced the name to check for an existing locked extension. With multi-byte text (Persian 2-byte chars, ZWNJ U+200C 3 bytes, emoji 4 bytes) the offset can fall inside a character -> Rust panic ("byte index is not a char boundary") -> whole window aborts. Fix: `trimmed.get(trimmed.len() - ext.len()..).map(|t| t.eq_ignore_ascii_case(ext)).unwrap_or(false)` (non-boundary => append ext). New host test `rename_with_persian_and_zwnj_never_panics` (Persian + ZWNJ, emoji, pass-through).
- Slow second click rename (`rust-explorer/src/ui.rs`): paint now records per-row name/label rects (`row_label_rects: (pane, row, rect)`) in Details, Content, List, SmallIcons, Tiles and icon-card views. On LBUTTONDOWN of the label of an already single-selected row (no Ctrl/Shift, not just-committed edit) a `SlowRenamePending` is stored; LBUTTONUP within 4px starts `TIMER_SLOW_RENAME` (450 ms); on fire, if still same pane/row/path + single selection + no text focus, `start_inline_rename(state, true)` opens the inline box with the extension locked. Cancelled by drag start (>=6px in WM_MOUSEMOVE), new mousedown, double click (WM_LBUTTONDBLCLK), and focus change.
- GitHub Actions: added `winlite/.github/workflows/build.yml` — ubuntu-latest, Rust stable + x86_64-pc-windows-gnu target, Zig 0.15.2, cargo-zigbuild 0.25.1, runs `scripts/build_all.sh x64`, runs host unit tests for win-lite-core/quicksearch/rust-taskbar/rust-explorer, uploads `bin/*.exe` artifact. Assumes repo root is the cargo workspace (see header comment).
- Verified: host `cargo test -p rust-explorer` 63 pass, windows `cargo check -p rust-explorer` clean, release cross-build OK, PE MZ/0x8664 checked, zip byte-match verified. Not run on real Windows.

Hashes round 21: rust-explorer `27bf9e18...` (2,140,672 B); taskbar `368de151...`; quicksearch `9173b3c5...`; settings `cb8e0731...`.

## Build
One crate at a time (3 GB VM), LTO off:
```
cargo zigbuild -j 1 --release --config 'profile.release.lto=false' \
  --config 'profile.release.codegen-units=16' \
  --target x86_64-pc-windows-gnu -p rust-taskbar   # 3,241,984 bytes
cargo zigbuild -j 1 --release --config 'profile.release.lto=false' \
  --config 'profile.release.codegen-units=16' \
  --target x86_64-pc-windows-gnu -p quicksearch    # 2,521,088 bytes
```
sha256: rust-taskbar `4b67c179…2487d07a`, quicksearch `e057fafd…a62e2cd`.
Delivered in `download/` + `winlite-all-fixes.zip` (with unchanged
rust-explorer.exe). Compile-verified + PE-checked only; never run on Windows.
