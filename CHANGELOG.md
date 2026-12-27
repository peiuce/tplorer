# Changelog

All notable changes to **tplorer** will be documented in this file.

The format is based on [Semantic Versioning](https://semver.org/).
To bump the version, update `version` in `Cargo.toml` — the window titlebar, Settings header, and build metadata automatically stay in sync.

## [0.2.1] - 2026-12-28

### Fixed & Improved
- **Per-Folder Sort Memory & Auto-Reset**: Custom sort/view settings (e.g., `Modified` in `Downloads`) now stay scoped strictly to that folder and automatically reset to the default (`Name` ascending) when navigating to folders without custom overrides.
- **Mixed Folder + File Modified Sort**: Sorting by `Modified` now always merges folders and files purely by modification timestamp regardless of the `Always sort folders first` setting.
- **Smarter First-Click Sort Direction**: Clicking `Modified`, `Created`, or `Size` now defaults to descending (newest / largest first) on the first click, and persists folder view overrides immediately.

## [0.2.0] - 2026-12-28

### Added
- **Fluent 2 Modern Compact UI (28px)**: 2-row slim header (unified Nav + Breadcrumb + Filter/Find + grouped action bar), native Windows 11 `Segoe UI Variable` & `Segoe Fluent Icons` vector glyphs, clean single-canvas rounded selection, soft translucent pill Age badges, connected rounded tabs with `×` close buttons, and Raycast-style soft-shadow modals.
- **My Computer (`내 PC`) Drive Overview**: Fixed top-most sidebar entry displaying all local & network drives with `Name`, `Type`, `Total Size`, `Used Space` (inline usage bar), `Free Space`, `Full %`, `Per Cluster`, `Vol Serial`, and `File System` — collected asynchronously with 2.5s network timeout defense.
- **Hybrid Non-Modal Floating Progress Card**: Quiet inline status bar for sub-second tasks; auto-expanding bottom-right progress card for >=1s operations with destination, live queue count, progress bar, speed, ETA, Pause/Resume, and instant Cancel.
- **`zoxide`-Style Instant Folder Jump (`Ctrl+J`)**: Real-time fuzzy jump across favorites, recent folders, and the built-in `InstantIndex`.
- **Dual-Pane Folder Compare (`F8` / `Compare`)**: Highlights unique, newer, or size-changed files on both panes.
- **Smart Clipboard Paste (`Ctrl+V`)**: Saves clipboard screenshots (`CF_BITMAP`) as `clipboard_YYYYMMDD_HHMMSS.png` (via WIC) or text (`CF_UNICODETEXT`) as `.txt` when no files are copied.
- **Standard Navigation Shortcuts & Tab Menu**: `Ctrl+Tab` / `Ctrl+Shift+Tab`, `Alt+Left` / `Alt+Right` / `Alt+Up`, plus Tab right-click menu (`Duplicate`, `Lock/Unlock`, `Close Other Tabs`, `Close Tab`).
- **Search Tab Enhancements**: Inline parent directory paths and right-click `Open Containing Folder` (opens in new tab and auto-selects the file).

### Improved & Fixed
- **Zero-Hang Network File Operations**: Moved Recycle Bin deletion (`Delete`) to the background worker, added Win32 `CancelSynchronousIo` kernel-level I/O abort, 3s pre-flight network reachability probe, 2s time-budgeted pre-scan, adaptive 256 KB SMB / 2 MB local buffers, and 100ms progress throttling.
- **Zero-Hang Async Icon & Preview Pipeline**: Moved per-file `.exe`/`.lnk`/`.ico` shell icon extraction to a dedicated background MTA worker (eliminating OneDrive/Desktop COM STA re-entrancy crashes), added 400ms network preview timeout, and fixed `DirWatcher` handle cleanup & debouncing.
- **Windows Text Preview Encoding**: Auto-decodes UTF-16 LE/BE (with/without BOM), UTF-8 (including 4KB edge truncation), and Windows CP949/ANSI so `.inf` / `.ini` / `.txt` files preview cleanly.
- **Clean Instant Window Exit**: Fixed `WM_CLOSE` COM/Direct2D teardown deadlock so closing the window is instant and never hangs.
- **Instant Search & DPI Fixes**: Fixed drive-prefixed wildcard queries (`d:*.pdf`), lazy-loading on restored tabs, Direct2D 1:1 DPI scaling, and eliminated all compiler warnings.

### Removed
- Trimmed redundant legacy modules (`HoverBox`, `Catalog` tab, `MiniTree` tab, `Tabsets`, `GhostFilter`, `VisualFilterPreset`, `Shred`/`Split`/`Join`, and `.xys` external script parser) for a leaner, faster codebase.

## [0.1.0] - 2026-12-06

### Added
- Native **Rust + Win32 + Direct2D/DirectWrite** portable file explorer with Dark/Light Fluent themes.
- **Built-in Everything-style Instant Indexer** (`FSCTL_ENUM_USN_DATA` MFT auto-mode + Rayon parallel fallback + `instant_index.bin` disk cache).
- **Dual Pane & Multi-Tab** workspace with `Ctrl+Shift+T` closed-tab restore, inactive-pane mouse wheel scrolling, and mouse Back/Forward buttons.
- **Expandable Hierarchical Folder Tree** (`▸`/`▾`), Quick Access, Local/Network drive separation, Recent folders, and Paper Folder virtual collections.
- **Native Win32 `EDIT` Controls** for Address Bar (`Alt+D` / `Ctrl+L`), Inline Rename (`F2` with stem-only toggle & auto-scroll), and selectable/copyable Preview & Quick Peek text.
- **Full Drag & Drop** (internal single/multi-item Move/Copy + native Windows OLE `DoDragDrop` drag-out + `DragQueryPoint` drag-in).
- **Smart Overwrite Conflict Dialog** (`Overwrite` / `Keep Both` / `Skip` / `Cancel` + `Apply to all`).
- **Batch Rename Live Preview Modal (`Ctrl+M`)** with tokens, regex find/replace, and `Ctrl+Z` Undo.
- **Rich Previews**: WIC GPU images, native **PDF Page 1** (`Windows.Data.Pdf`), Video/Office/SVG thumbnails (`IShellItemImageFactory`), Markdown/HTML, Text/Code, and Hex Dump (each toggleable in `F9` Settings).
- **ZIP Virtual Folder** browsing + `Extract ZIP Here` / `Compress to ZIP`.
- **0ms Customizable Right-Click Menu** with custom `.exe` tools (`Shift`/`Ctrl` + Right-Click for full Windows Shell menu), configurable `Ctrl+~` Terminal (`PowerShell` / `CMD`), per-file `.exe`/`.lnk`/`.ico` icons, and offline network drive timeout defense.
