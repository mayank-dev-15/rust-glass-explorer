# rust-glass-explorer

Fast, GPU-accelerated Windows file explorer and optional desktop dock written in Rust (`eframe`/`egui` + Win32 DWM).

## Features

- **Parallel filesystem & drive enumeration**: Threaded directory reads (`rayon`), Win32 `GetLogicalDrives` / `GetDiskFreeSpaceExW` storage bars, and generation-cancelled async previews.
- **Win32 DWM Dark Glass**: Transparent `glow` viewport using `DwmSetWindowAttribute` (Acrylic, Mica Dark, Tabbed Mica, Frosted Slate) with damped-spring UI transitions.
- **Multi-Tab & Dual-Pane**: Tabs (`Ctrl+T`/`Ctrl+W`), split dual-pane (`Ctrl+\`), editable breadcrumbs (`Ctrl+L`), and 3 view modes (`List`, `Grid`, `SplitPreview`).
- **Instant Fuzzy Search (`Ctrl+K`)**: Generation-cancelled BFS fuzzy file and command palette.
- **File Operations**: Open, Open With, Copy/Cut/Paste, Rename (`F2`), New Folder (`Ctrl+Shift+N`), Recycle Bin delete (`Del`), and Open Terminal.
- **Standalone Glass Dock**: Bottom quick-launch dock with live Win32 clock and toggleable floating/desktop shell mode.

## Build

Requires Rust (`x86_64-pc-windows-gnu` or `x86_64-pc-windows-msvc`):

```powershell
cargo build --release
cargo test
```
