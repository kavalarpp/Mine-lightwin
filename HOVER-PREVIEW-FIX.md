# Hover-preview handoff fix (rust-taskbar, upstream v0.4.5)

## Symptom

Hovering a running app button on the Win-Lite taskbar showed the window preview, but
moving the mouse toward the preview made it disappear before the cursor reached it.
Left-clicking the button worked (the preview is pinned to "sticky" on click), only
hover was broken.

## Cause

In `rust-taskbar/src/bar_ui.rs`, the `WM_MOUSEMOVE` handler (branch
`else if hover_changed { if is_hover_preview_visible() { ... } }`) treated any pointer
movement onto something that was not another previewable `AppItem` button as "leave":
it cleared `hover_preview_anchor`, killed `TIMER_PREVIEW_LEAVE` and called
`hide_flyout()` immediately.

The gap between the taskbar icon and the preview window is not part of any app button
(and the preview window belongs to the flyout, not the bar), so the very first mouse
move toward the preview hit that branch and closed it. The grace-period / "bridge"
logic that already existed in the `TIMER_PREVIEW_LEAVE` handler
(`is_cursor_in_flyout_or_bridge`, `preview_leave_since`) was never reached, because the
timer was killed and the flyout hidden first.

## Fix

Only two things change in `bar_ui.rs` (see `dist/rust-taskbar-hover-fix.patch`):

1. While a hover preview is visible and the pointer moves onto something that is not
   another previewable app button, the preview and its anchor are kept. Instead the
   handler records `preview_leave_since` (first time outside) and re-arms
   `TIMER_PREVIEW_LEAVE` (100 ms). Moving onto a *different* previewable app button
   still switches the preview as before.
2. The leave grace period is now a named constant, `PREVIEW_LEAVE_GRACE_MS = 320`
   (was a hard-coded 260 ms inside the timer handler).

With that, the existing timer logic does the work it was written for: the preview stays
up while the pointer is over the preview window, inside the bridge between the preview
and its icon, or back on the same icon; it hides once the pointer has been somewhere
else for ~0.32 s (e.g. over empty taskbar, another non-running button, the desktop).
Hovering the preview also keeps working because the flyout's own `WM_MOUSELEAVE` does
not hide hover previews.

## Build

Cross-compiled with the project's own toolchain (see `scripts/build_all.sh`):

```sh
zig dlltool shim + cargo-zigbuild
cargo zigbuild --release --target x86_64-pc-windows-gnu -p rust-taskbar
```

Tool versions used: rustc/cargo 1.100.1, Zig 0.15.2 (provides `zig rc` for
`build.rs` and `zig dlltool`), cargo-zigbuild 0.25.1.
Output: `rust-taskbar.exe`, 1,275,392 bytes, PE32+ x86_64, Windows GUI subsystem,
SHA-256 `9448c666b764f699550e15877882308b85e3785521a51d3645de3a32178275a6`
(identical on rebuild).

**Not run on Windows**: the binary was checked for valid PE headers/icon only; the
hover behaviour itself still needs a quick try on a real Windows desktop.

## Install / try it

Default Win-Lite install location is `%LOCALAPPDATA%\WinLite`; the taskbar binary is
`%LOCALAPPDATA%\WinLite\bin\rust-taskbar.exe`.

1. Exit the running Win-Lite taskbar (tray menu → Exit, or
   `rust-taskbar.exe --restore-native` if you need the stock taskbar back).
2. Replace `%LOCALAPPDATA%\WinLite\bin\rust-taskbar.exe` with `dist/rust-taskbar.exe`
   from this workspace (make a backup copy of the old file first if you like).
3. Start Win-Lite's Rust Taskbar again (Start Menu shortcut or sign out/in).
4. Hover a running app's icon; when the preview appears, move the mouse up to it and
   it should stay open. Move away and it should close after about a third of a second.

To go back, restore the backup copy of `rust-taskbar.exe`.

## Roll back the source change

```sh
cd winlite && patch -R -p1 < ../dist/rust-taskbar-hover-fix.patch
```
