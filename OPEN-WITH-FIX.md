# "Open with" fix (Dec 24 2026)

## Symptom
Opening a file with no registered handler (no default app) did nothing, both in
Rust Explorer and from the search bar.

## Cause
`ShellExecuteW` returns an error code <= 32 and shows no UI when there is no
association: `SE_ERR_ASSOCINCOMPLETE` (27), `SE_ERR_NOASSOC` (31) or
`ERROR_NO_ASSOCIATION` (1155). Both call sites ignored the return value.

## Fix
- `rust-explorer/src/fs_win.rs`: `shell_open()` captures the `ShellExecuteW` result.
  If `params` is `None`, the target is an existing file and the code is 27/31/1155,
  it calls the new `show_open_with_dialog()` which invokes
  `SHOpenWithDialog(hwnd, OPENASINFO { pcszFile, oaifInFlags: OAIF_ALLOW_REGISTRATION | OAIF_EXEC })`.
- `quicksearch/src/win_util.rs`: same fallback in `shell_execute()` when the verb is
  `"open"` and `params` is `None`.
- No Cargo features were added; `Win32_UI_Shell` was already enabled in both crates.

## Build
Dev VM has a 3 GB memory cgroup; compiling the `windows` 0.58 crate for all three
crates at once ran out of memory. Building each crate separately worked:

```
cargo zigbuild -j 1 --release --config 'profile.release.lto=false' \
  --config 'profile.release.codegen-units=16' \
  --target x86_64-pc-windows-gnu -p quicksearch
cargo zigbuild -j 1 --release --config 'profile.release.lto=false' \
  --config 'profile.release.codegen-units=16' \
  --target x86_64-pc-windows-gnu -p rust-explorer
```

Outputs: `rust-explorer.exe` (2,130,432 bytes, sha256 `2da39ccb…f0ff3a`),
`quicksearch.exe` (2,522,624 bytes, sha256 `574b6b8c…f42cad`).
LTO is off for these builds (slightly larger binaries than upstream CI).

## Follow-up (same day): explicit "Open with..." menu entry
The user reported the automatic fallback did not appear. Rust Explorer's normal
right-click opens its own custom menu (`show_context_menu` in `ui.rs`), so a new
`CMD_OPEN_WITH` entry "Open with..." was added right under "Open". It calls
`show_open_with_dialog(hwnd, path)` directly for the focused/selected file
(non-folders), after the STATE lock is released. `show_shell_context_menu` in
`shell_menu.rs` (More options / Shift+right-click) was left unchanged.

## Verification
Compiled clean (only pre-existing unused-function warnings in `vectors.rs`), PE32+
x64 headers checked. Not executed on Windows.
