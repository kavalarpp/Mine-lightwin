# Right-click menu changes (Dec 24 2026, round 2)

## Removed from Rust Explorer's file right-click menu (`show_context_menu`)
- "Quick Look" (`CMD_QUICKLOOK`) — code path kept, still reachable via Space key.
- "Open in new tab" (`CMD_OPEN_NEW_TAB`) — tab "+" button still works.
- "Compress to ZIP" / "Compress to 7z" (`CMD_COMPRESS_ZIP`/`CMD_COMPRESS_7Z`) — still
  available in the Windows menu via "More options" / Shift+right-click.

## Added
- "Pin to taskbar" (`CMD_PIN_TASKBAR` = 2036) and "Pin to Start" (`CMD_PIN_START` = 2037),
  shown only for a single selected app file (.exe, .lnk, .bat, .cmd, .com, .msc, .appref-ms).
- `fs_win::pin_to_taskbar(path)`: `FindWindowW("RustTaskbarClass")` + `WM_COPYDATA`
  (`dwData = 0x5049_4E31`, UTF-8 path). The bar's `bar_wnd_proc` answers `LRESULT(1)` and
  pins via `pins_from_paths()` (same .lnk-resolution logic as drop-to-pin), then
  `deduplicate_pins`, `save_pinned`, `update_secondary_bars_windows`.
  If the bar is not running, the status bar says "Win-lite taskbar is not running".
- `fs_win::pin_to_start(path)`: spawns the sibling `quicksearch.exe --pin-start <stem>`.
  quicksearch's `main` handles `--pin-start` headlessly: appends the name to
  `%LOCALAPPDATA%\quicksearch\pinned.json` (loading the curated defaults on first use),
  then sends `COPYDATA_PIN_START` (0x5153_0003) to a running Start window, whose
  `WM_COPYDATA` handler calls `add_start_pin` so it appears immediately.

## Fixed: "Change file extension" renamed the whole file
It called `start_inline_rename(state, false)` (full-name edit, selection selects all).
Now `start_extension_rename` sets `rename_locked_stem = Some(stem)` and puts only the
current extension (without dot) in the edit buffer, selected. The inline box draws the
stem greyed + "." and only the extension is editable. `commit_text_edit` rebuilds
`stem.ext` (or just `stem` if cleared). Normal "Rename" is unchanged.

## Build
Built one crate at a time (3 GB VM):
```
cargo zigbuild -j 1 --release --config 'profile.release.lto=false' \
  --config 'profile.release.codegen-units=16' \
  --target x86_64-pc-windows-gnu -p quicksearch   # 2,524,672 bytes
cargo zigbuild -j 1 --release --config 'profile.release.lto=false' \
  --config 'profile.release.codegen-units=16' \
  --target x86_64-pc-windows-gnu -p rust-explorer # 2,136,064 bytes
cargo zigbuild -j 1 --release --config 'profile.release.lto=false' \
  --config 'profile.release.codegen-units=16' \
  --target x86_64-pc-windows-gnu -p rust-taskbar  # 3,252,736 bytes (hover fix + pin handler)
```
sha256: rust-explorer `4b3079e2…e2d1d53a`, quicksearch `80e51c2b…102106d8f8`,
rust-taskbar `aefeeee0…36c289`. Delivered as `winlite-menu-fix.zip` and in `download/`.
Compile-verified + PE-checked only; never run on Windows.
