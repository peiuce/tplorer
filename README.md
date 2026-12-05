# tplorer

**English** | [한국어](README.ko.md)

An ultra-fast, native Windows file explorer inspired by **XYplorer** and **OneCommander**, written in **Rust + Win32 + Direct2D/DirectWrite**.

Single ~2.7 MB portable native executable with zero Electron/WebView2 overhead, hardware-accelerated UI, and a built-in Everything-style instant search indexer.

---

## Key Features

### Performance & Architecture
- **Native Win32 + Direct2D / DirectWrite**: 60fps hardware-accelerated rendering, Per-Monitor DPI v2, DWM dark titlebar.
- **Ultra-Fast Directory Scanning**: `FindFirstFileExW(FindExInfoBasic, FIND_FIRST_EX_LARGE_FETCH)`, `\\?\` long-path support, Rayon parallel natural sorting, and `ReadDirectoryChangesW` live updates.
- **Built-in Everything-Style Instant Indexer**:
  - Auto-uses **NTFS MFT (`FSCTL_ENUM_USN_DATA`)** when running elevated, or **Rayon parallel `FindFirstFileExW`** for standard users.
  - Persistent binary cache (`data\instant_index.bin`) for instant startup search.
  - Supports multi-token AND queries, `ext:pdf` / `*.rs`, `folder:` / `file:`, `path:`, and `!exclude`.
- **Offline Network Drive Protection**: Non-blocking 2.5s async timeout guard prevents UI freezes on offline NAS/UNC shares.
- **Fully Portable**: All settings and caches live under `<exe_dir>\data\` (overridable via `Startup.ini`).

### File Management & Navigation
- **Dual Pane & Multi-Tab**: Vertical/Horizontal dual-pane split, tab locking/pinning, middle-click close, `Ctrl+Shift+T` reopen closed tab, Tabsets, and Mouse Back/Forward (`XBUTTON1`/`XBUTTON2`).
- **Expandable Hierarchical Folder Tree**: Lazy-loaded subfolder tree (`▸`/`▾`) under Drives, Quick Access, Network (mapped + custom UNC), Recent folders, and Paper Folder virtual collections.
- **Native Address Bar & Inline Rename**:
  - Clickable breadcrumbs + native Win32 `EDIT` (`Alt+D` / `Ctrl+L` / empty-space click) with full selection, caret, and IME support.
  - Native `F2` inline rename with smart stem-only selection (`F2` again toggles full name) and horizontal auto-scroll for long filenames.
- **Full Drag & Drop**: Single & multi-item drag between panes, subfolders, tabs, breadcrumbs, left-panel nodes, Paper Folder, plus native Windows **OLE `DoDragDrop`** drag-out to external apps and `DragQueryPoint` drag-in.
- **Dedicated Background Copy/Move Engine**: 2 MB buffered queue with pause/resume and an interactive **Smart Overwrite Conflict Dialog** (`Overwrite` / `Keep Both` / `Skip` / `Cancel` + `Apply to all`).
- **Multi-Level Undo / Redo**: `Ctrl+Z` / `Ctrl+Y` for renames, folder creations, and batch operations.

### Preview & Power Tools
- **Selectable Preview Panel & Spacebar Quick Peek**:
  - Images (WIC GPU), **PDF Page 1** (native `Windows.Data.Pdf`), Video/Office/SVG thumbnails (`IShellItemImageFactory`), Markdown/HTML (`W` opens Web View), Source Code/Text, and optional Hex Dump.
  - Native read-only multiline text selection & copy for preview text, metadata, and SHA-256 / MD5 hashes.
- **Batch Rename Modal (`Ctrl+M`)**: Live `Before → After` preview with tokens (`<name>`, `<num:3>`, `<ext>`) and regex find/replace.
- **ZIP Virtual Folder & Extract/Compress**: Instant Central Directory ZIP browsing + `Extract ZIP Here` and `Compress to ZIP`.
- **0ms Custom Right-Click Menu**: Instant zero-DLL menu (customizable in `F9` Settings with custom `.exe` apps); hold `Shift` or `Ctrl` + Right-Click anytime for the full Windows Shell `IContextMenu`.
- **More**: OneCommander-style Age Badge column, Folder Sizes with inline bars, Duplicate Finder (Size → 4KB → SHA-256), Content Grep (`memchr` + `rayon`), Color Labels (`Ctrl+1..6`), and Command Palette (`Ctrl+K`).

---

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Alt+D` / `Ctrl+L` | Focus Address Bar (select all) |
| `Ctrl+T` / `Ctrl+W` / `Ctrl+Shift+T` | New Tab / Close Tab / Reopen Closed Tab |
| `Ctrl+F` / `Ctrl+Shift+F` | Live Filter Box / Built-in Instant Global Search |
| `Space` | Expanded Quick Peek Preview (Images, PDF, Text/Code) |
| `F2` | Native Inline Rename (`F2` again toggles stem/full name) |
| `Ctrl+M` | Batch Rename Live Preview Modal |
| `Ctrl+~` | Open Terminal Here (`PowerShell` or `CMD`, configurable in `F9`) |
| `Ctrl+K` | Command Palette & Built-in Commands |
| `Ctrl+1..6` / `Ctrl+0` | Apply / Clear Color Label |
| `Ctrl+Shift+H` | Compute SHA-256 & MD5 Hash |
| `Ctrl+Shift+P` | Add Selection to Paper Folder |
| `F9` | Settings (`General` / `Preview & Cols` / `Context Menu`) |
| `Shift` or `Ctrl` + Right-Click | Full Native Windows Shell Context Menu |

---

## Building from Source

### Prerequisites
- Windows 10 / 11 (x64)
- Rust toolchain (`x86_64-pc-windows-msvc`, Rust 2024 edition / `rustc 1.85+`)

### Build & Test
```powershell
cargo test
cargo build --release
```

The standalone portable executable is generated at:
```text
target\release\tplorer.exe
```

---

## License

MIT
