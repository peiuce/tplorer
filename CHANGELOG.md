# Changelog

All notable changes to **tplorer** will be documented in this file.

The format is based on [Semantic Versioning](https://semver.org/).
To bump the version, update `version` in `Cargo.toml` — the window titlebar, Settings header, and build metadata automatically stay in sync.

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
