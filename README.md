# tplorer

**English** | [한국어](README.ko.md)

An ultra-fast, native Windows file explorer inspired by **XYplorer** and **OneCommander**, written in **Rust + Win32 + Direct2D/DirectWrite**.

Single ~2.7 MB portable native executable with zero Electron/WebView2 overhead, hardware-accelerated UI, and a built-in Everything-style instant search indexer.

---

## Key Features

### Performance & Architecture
- **Native Win32 + Direct2D / DirectWrite (Fluent 2 UI)**: 60fps hardware-accelerated rendering, 2-row slim header, native `Segoe Fluent Icons` vector glyphs, Per-Monitor DPI v2, and DWM dark titlebar.
- **Ultra-Fast Directory Scanning**: `FindFirstFileExW(FindExInfoBasic, FIND_FIRST_EX_LARGE_FETCH)`, `\\?\` long-path support, Rayon parallel natural sorting, and debounced `ReadDirectoryChangesW` live updates.
- **Built-in Everything-Style Instant Indexer**:
  - Auto-uses **NTFS MFT (`FSCTL_ENUM_USN_DATA`)** when running elevated, or **Rayon parallel `FindFirstFileExW`** for standard users.
  - Persistent binary cache (`data\instant_index.bin`) for instant startup search.
  - Supports multi-token AND queries, `d:*.pdf` / `ext:pdf`, `folder:` / `file:`, `path:`, and `!exclude`.
- **Zero-Hang Network & OneDrive Defense**: Non-blocking timeouts across directory scan (2.5s), network file ops (3s pre-flight + Win32 `CancelSynchronousIo`), preview reads (400ms), and background MTA shell icon extraction.
- **Fully Portable**: All settings and caches live under `<exe_dir>\data\` (overridable via `Startup.ini`).

### File Management & Navigation
- **My Computer Overview**: Fixed top sidebar view showing all local & network drives with Type, Total/Used/Free Space, inline usage bar, Full %, Cluster Size, Volume Serial, and File System.
- **Per-Folder View & Sort Memory**: Custom sort/view overrides stay scoped to each folder (e.g., `Modified` in `Downloads` mixes folders and files purely by timestamp) and automatically reset to `Name` ascending on other folders.
- **Dual Pane & Multi-Tab**: Vertical/Horizontal dual-pane split, **Dual-Pane Folder Compare (`F8`)**, tab right-click menu (`Duplicate` / `Lock` / `Close Others`), `×` close button, `Ctrl+Tab` cycling, `Ctrl+Shift+T` reopen closed tab, and `Alt+Arrows` / mouse side buttons.
- **`zoxide`-Style Quick Folder Jump (`Ctrl+J`)**: Fuzzy jump across favorites, recent folders, and the built-in instant index.
- **Expandable Hierarchical Folder Tree**: `My Computer`, Local Drives (`▸`/`▾`), Network (mapped + custom UNC), Quick Access, Recent folders, and Paper Folder virtual collections.
- **Native Address Bar & Inline Rename**:
  - Clickable breadcrumbs + native Win32 `EDIT` (`Alt+D` / `Ctrl+L` / empty-space click) with full selection, caret, and IME support.
  - Native `F2` inline rename with smart stem-only selection (`F2` again toggles full name) and horizontal auto-scroll for long filenames.
- **Full Drag & Drop + Smart Clipboard Paste**: Single & multi-item drag internally + native Windows **OLE `DoDragDrop`** drag-out; `Ctrl+V` auto-saves clipboard screenshots (`.png`) or text (`.txt`) when no files are copied.
- **Non-Hanging Background File Ops & Hybrid Progress Card**: Adaptive 2 MB local / 256 KB SMB buffered queue for Copy/Move/Delete (including Recycle Bin), interactive **Smart Overwrite Conflict Dialog**, and a non-modal bottom-right floating progress card with Pause/Resume & instant kernel-level Cancel.
- **Multi-Level Undo / Redo**: `Ctrl+Z` / `Ctrl+Y` for renames, folder creations, and batch operations.

### Preview & Power Tools
- **Selectable Preview Panel & Spacebar Quick Peek**:
  - Images (WIC GPU), **PDF Page 1** (native async `Windows.Data.Pdf`), Video/Office/SVG thumbnails (`IShellItemImageFactory`), Markdown/HTML (`W` opens Web View), Text/Code (UTF-8, UTF-16 LE/BE, and Windows CP949/ANSI), and optional Hex Dump.
  - Native read-only multiline text selection & copy for preview text, metadata, and SHA-256 / MD5 hashes.
- **Batch Rename Modal (`Ctrl+M`)**: Live `Before → After` preview with tokens (`<name>`, `<num:3>`, `<ext>`) and regex find/replace.
- **ZIP Virtual Folder & Extract/Compress**: Instant Central Directory ZIP browsing + `Extract ZIP Here` and `Compress to ZIP`.
- **0ms Custom Right-Click Menu**: Instant zero-DLL menu (customizable in `F9` Settings with custom `.exe` apps); hold `Shift` or `Ctrl` + Right-Click anytime for the full Windows Shell `IContextMenu`.
- **More**: Soft pill Age Badge column, Folder Sizes with inline bars, Duplicate Finder (Size → 4KB → SHA-256), Content Grep (`memchr` + `rayon`), Color Labels (`Ctrl+1..6`), and Command Palette (`Ctrl+K`).

---

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Alt+D` / `Ctrl+L` | Focus Address Bar (select all) |
| `Alt+Left` / `Alt+Right` / `Alt+Up` | Back / Forward / Go Up (to My Computer from drive root) |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Cycle Tabs Forward / Backward |
| `Ctrl+T` / `Ctrl+W` / `Ctrl+Shift+T` | New Tab / Close Tab / Reopen Closed Tab |
| `Ctrl+J` | Instant Fuzzy Folder Jump (`zoxide`-style) |
| `Ctrl+F` / `Ctrl+Shift+F` | Live Filter Box / Built-in Instant Global Search |
| `F8` | Dual-Pane Folder Compare |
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
