# rust-glass-explorer

Fast, GPU-accelerated Windows file explorer and optional desktop shell suite written in Rust (`eframe`/`egui` + Win32 DWM).

By default, launching the app makes no registry or system configuration changes.

## Suite Modes & CLI Flags

Switch modes via `Ctrl+1`..`Ctrl+5`, the toolbar, the bottom dock, the Dynamic Island, or CLI flags:

| Mode | Shortcut | CLI Flag | Description |
| :--- | :--- | :--- | :--- |
| Files | `Ctrl+1` | *(default)* | Multi-tab, dual-pane explorer with archive browsing, Quick Look, batch rename, and indexed search |
| Tasks | `Ctrl+2` | `--tasks`, `--task-manager` | Win32 CPU/RAM/battery monitor with sparklines, ring gauges, sortable process list, and confirmed End Task |
| Cleaner | `Ctrl+3` | `--cleaner`, `--disk-cleaner` | Parallel scanner for safe temp/cache targets, Recycle Bin query/empty, dry-run preview, and top-N largest items analyzer |
| Launchpad | `Ctrl+4` | `--launchpad`, `--apps` | Full-screen frosted searchable grid of Start Menu apps |
| Desktop | `Ctrl+5` | `--shell`, `--desktop` | Top Menu Bar, floating Dynamic Island, Desktop Widgets and icons, and bottom 3-zone dock |

Additional CLI flags:

- `--dock` — Start as a standalone floating bottom dock.
- `-h`, `--help` — Print usage information and exit.

## Features

- **Liquid Glass UI**: Translucent obsidian surfaces with curved top specular sheen, inner Fresnel rim, soft shadows, and Win32 DWM backdrop attributes (`Acrylic`, `Mica Dark`, `Tabbed Mica`, `Frosted Slate`).
- **Dynamic Island**: Top-edge floating HUD pill that spring-expands from compact clock/CPU/RAM/battery indicators into sparklines, Win32 media keys (`Prev`, `Play/Pause`, `Next`, `Mute`), focus timer controls, quick search, and mode switching.
- **Desktop Widgets**: Glass Clock, Live CPU/RAM Sparkline card, Drive Storage card, auto-saving Quick Notes scratchpad (`%APPDATA%\rust-glass-explorer\quick_notes.txt`), and `%USERPROFILE%\Desktop` icon grid.
- **Explorer & Archives**: Threaded directory listing (`rayon`), Win32 shell icons, live directory watcher, inline ZIP/APK/JAR/DOCX/XLSX/WHL browsing with async PowerShell extraction, Quick Look (`Space`) modal preview, and Batch Rename (`Ctrl+R`).
- **Instant Indexed Search**: Background `rayon` file indexer with binary disk cache (`ext:`, `*.ext`, `type:dir`, `type:file`, prefix/fuzzy matching) wired into `Ctrl+K` with fallback directory BFS.
- **3-Zone Glass Dock**: Start menu with two-step confirmed power menu (`Lock`, `Sleep`, `Restart`, `Shutdown`), `EnumWindows` live window list, quick utilities, and Win32 clock.
- **Read-Only Shell Settings Modal**: Displays current `HKCU`/`HKLM` Winlogon `Shell` values and recovery instructions without editing the registry.

## Keyboard Shortcuts

| Shortcut | Scope | Action |
| :--- | :--- | :--- |
| `Ctrl+1` .. `Ctrl+5` | Global | Switch suite mode (`Files`, `Tasks`, `Cleaner`, `Launchpad`, `Desktop`) |
| `Ctrl+K` | Global | Open instant indexed search & command palette |
| `Esc` | Global | Dismiss active modal, Quick Look, Launchpad, or palette |
| `?` | Global / Files | Toggle keyboard shortcuts overlay |
| `Space` | Files | Open/close Quick Look preview |
| `Ctrl+R` | Files | Open Batch Rename modal |
| `Ctrl+\` | Files | Toggle dual-pane view |
| `Ctrl+B` | Files | Toggle sidebar |
| `Ctrl+D` | Files | Toggle bottom dock |
| `Ctrl+L` | Files | Focus address bar |
| `Ctrl+T` / `Ctrl+W` | Files | New tab / Close tab |
| `Ctrl+Tab` / `Tab` | Files | Cycle tabs / Switch active pane (in dual-pane mode) |
| `Ctrl+Shift+N` | Files | Create new folder |
| `Alt+Left` / `Alt+Right` | Files | Navigate back / forward |
| `Alt+Up` / `Backspace` / `h` | Files | Go to parent directory (or exit archive folder) |
| `Enter` / `l` | Files | Open selected item or enter directory/archive |
| `j` / `k` / `ArrowDown` / `ArrowUp` | Files | Move selection down / up |
| `gg` / `G` | Files | Jump to first / last item |
| `F2` / `Del` / `F5` | Files | Rename / Move to Recycle Bin / Refresh |
| `Ctrl+C` / `Ctrl+X` / `Ctrl+V` | Files | Copy / Cut / Paste |
| `Alt+Enter` | Files | Open Properties dialog |

## Safe Winlogon Shell Switching (Opt-In)

Always test Desktop mode on top of Windows Explorer first:

```powershell
.\target\release\rust-glass-explorer.exe --shell
```

Helper scripts are provided in `scripts/` (never run automatically by the app):

- **Preview changes without editing the registry**:
  ```powershell
  .\scripts\enable-rust-shell.ps1 -WhatIf
  ```
- **Enable as per-user shell** (backs up current `HKCU:\Software\Microsoft\Windows NT\CurrentVersion\Winlogon` `Shell` value to `%APPDATA%\rust-glass-explorer\winlogon-shell-backup.json` and prompts for confirmation):
  ```powershell
  .\scripts\enable-rust-shell.ps1
  ```
- **Restore Windows Explorer** (removes the HKCU override if originally unset, or sets `Shell` back to `explorer.exe`; supports `-FromBackup`, `-ForceExplorer`, and `-LaunchExplorer`):
  ```powershell
  .\scripts\restore-windows-explorer.ps1
  ```

### Emergency Recovery

If a custom shell fails to start at sign-in:

1. Press `Ctrl+Alt+Del` -> **Task Manager** -> **Run new task**.
2. Type `explorer.exe` and press `Enter`.
3. Run `.\scripts\restore-windows-explorer.ps1`.

## Build & Test

Requires Rust (`x86_64-pc-windows-gnu` with MSYS2 MinGW-w64 `dlltool.exe` on `PATH`, or `x86_64-pc-windows-msvc`):

```powershell
$env:PATH = "C:\msys64\mingw64\bin;$env:PATH"
cargo +stable-x86_64-pc-windows-gnu test --offline
cargo +stable-x86_64-pc-windows-gnu build --release --offline
```
