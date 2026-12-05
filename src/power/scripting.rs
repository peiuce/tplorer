use std::fs;
use std::path::Path;

/// Stage 2 (2.26 & 2.27): Built-in Command & Scripting Language parser (`.xys` compatible workflow).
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
    Ghost,
    Dual,
    Theme,
    Duplicates,
    Sync { verify_hash: bool },
    Sizes,
    CopyTree,
    Hash,
    Shred,
    Split(u64),
    Join,
    ReadOnly,
    SaveTabset,
    LoadTabset(String),
    RunScript(String),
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
        "ghost" => ScriptCmd::Ghost,
        "dual" => ScriptCmd::Dual,
        "theme" => ScriptCmd::Theme,
        "dup" | "duplicates" => ScriptCmd::Duplicates,
        "sync" => ScriptCmd::Sync {
            verify_hash: arg.eq_ignore_ascii_case("hash") || arg.eq_ignore_ascii_case("sha256"),
        },
        "sizes" | "foldersize" => ScriptCmd::Sizes,
        "copytree" => ScriptCmd::CopyTree,
        "hash" | "sha256" => ScriptCmd::Hash,
        "shred" => ScriptCmd::Shred,
        "split" => ScriptCmd::Split(arg.parse::<u64>().unwrap_or(10)),
        "join" => ScriptCmd::Join,
        "readonly" => ScriptCmd::ReadOnly,
        "tabset" => ScriptCmd::SaveTabset,
        "loadset" => ScriptCmd::LoadTabset(arg),
        "run" | "script" => ScriptCmd::RunScript(arg),
        _ => ScriptCmd::Unknown(trimmed.to_string()),
    })
}

pub fn load_script_file(path: &Path) -> Result<Vec<ScriptCmd>, String> {
    let content = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut cmds = Vec::new();
    for line in content.lines() {
        if let Some(cmd) = parse_command(line) {
            cmds.push(cmd);
        }
    }
    Ok(cmds)
}

pub const COMMAND_HINTS: &[(&str, &str)] = &[
    ("sizes", "Calculate all subfolder sizes + inline bars (2.22)"),
    ("dup", "Find duplicate files via 3-stage SHA-256 (2.18)"),
    ("sync", "Sync Active Pane -> Other Pane ('sync hash' for SHA-256) (2.19)"),
    ("rename trip_<num:03>", "Batch Rename selected files (or s/old/new/) (2.21)"),
    ("grep <text>", "Fast SIMD content search across subfolders (2.17)"),
    ("report html", "Export directory report (txt / csv / html) (2.23)"),
    ("copytree", "Copy empty folder structure to other pane (2.23)"),
    ("branch", "Toggle Branch / Flat View (2.4)"),
    ("ghost", "Toggle Ghost Filter (hide dotfiles/clutter) (2.11)"),
    ("hash", "Compute SHA-256 + MD5 of selected file (2.16)"),
    ("addtag <tag>", "Add text tag to selected file(s) (2.8)"),
    ("findtag <query>", "Search files by tag/label/comment (2.8)"),
    ("tabset", "Save current pane tabs as workspace Tabset (2.3)"),
    ("loadset Workspace 1", "Restore a saved Tabset (2.3)"),
    ("split 10", "Split selected file into 10MB parts (2.25)"),
    ("join", "Join selected .part001 split files (2.25)"),
    ("readonly", "Toggle Read-Only attribute on selected file(s) (2.25)"),
    ("shred", "Secure 3-pass shred selected file(s) (2.25)"),
    ("label red", "Apply color label (red/orange/yellow/green/blue/purple/none)"),
    ("run script.xys", "Execute built-in .xys automation script (2.26)"),
];
