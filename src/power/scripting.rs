/// Lightweight Command Palette action parser (`Ctrl+K`).
#[derive(Debug, Clone)]
pub enum ScriptCmd {
    Goto(String),
    NewDir(String),
    NewFile(String),
    Filter(String),
    Find(String),
    Grep(String),
    Rename(String),
    Label(String),
    AddTag(String),
    Comment(String),
    FindTag(String),
    Report(String),
    Branch,
    Dual,
    Compare,
    Theme,
    Duplicates,
    Sync { verify_hash: bool },
    Sizes,
    CopyTree,
    Hash,
    ReadOnly,
    Unknown(String),
}

pub fn parse_command(line: &str) -> Option<ScriptCmd> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with("//") || trimmed.starts_with('#') {
        return None;
    }
    let mut parts = trimmed.splitn(2, char::is_whitespace);
    let verb = parts.next()?.to_lowercase();
    let arg = parts.next().unwrap_or("").trim().trim_matches('"').to_string();

    Some(match verb.as_str() {
        "goto" | "cd" => ScriptCmd::Goto(arg),
        "newdir" | "mkdir" => ScriptCmd::NewDir(arg),
        "newfile" | "touch" => ScriptCmd::NewFile(arg),
        "filter" => ScriptCmd::Filter(arg),
        "find" => ScriptCmd::Find(arg),
        "grep" | "content" => ScriptCmd::Grep(arg),
        "rename" | "batchrename" => ScriptCmd::Rename(arg),
        "label" | "tag" => ScriptCmd::Label(arg),
        "addtag" => ScriptCmd::AddTag(arg),
        "comment" => ScriptCmd::Comment(arg),
        "findtag" => ScriptCmd::FindTag(arg),
        "report" | "export" => ScriptCmd::Report(if arg.is_empty() { "html".into() } else { arg }),
        "branch" | "flat" => ScriptCmd::Branch,
        "dual" => ScriptCmd::Dual,
        "compare" | "diff" => ScriptCmd::Compare,
        "theme" => ScriptCmd::Theme,
        "dup" | "duplicates" => ScriptCmd::Duplicates,
        "sync" => ScriptCmd::Sync {
            verify_hash: arg.eq_ignore_ascii_case("hash") || arg.eq_ignore_ascii_case("sha256"),
        },
        "sizes" | "foldersize" => ScriptCmd::Sizes,
        "copytree" => ScriptCmd::CopyTree,
        "hash" | "sha256" => ScriptCmd::Hash,
        "readonly" => ScriptCmd::ReadOnly,
        _ => ScriptCmd::Unknown(trimmed.to_string()),
    })
}

pub const COMMAND_HINTS: &[(&str, &str)] = &[
    ("compare", "Compare Dual Panes — highlight newer / unique files (F8)"),
    ("sizes", "Calculate all subfolder sizes + inline bars"),
    ("dup", "Find duplicate files via 3-stage SHA-256"),
    ("sync", "Sync Active Pane -> Other Pane ('sync hash' for SHA-256)"),
    ("rename trip_<num:03>", "Batch Rename selected files (or Ctrl+M modal)"),
    ("grep <text>", "Fast SIMD content search across subfolders"),
    ("report html", "Export directory report (txt / csv / html)"),
    ("copytree", "Copy empty folder structure to other pane"),
    ("branch", "Toggle Branch / Flat View (Ctrl+B)"),
    ("hash", "Compute SHA-256 + MD5 of selected file (Ctrl+Shift+H)"),
    ("addtag <tag>", "Add text tag to selected file(s)"),
    ("findtag <query>", "Search files by tag/label/comment"),
    ("readonly", "Toggle Read-Only attribute on selected file(s)"),
    ("label red", "Apply color label (red/orange/yellow/green/blue/purple/none)"),
];
