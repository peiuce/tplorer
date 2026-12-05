use std::fs;
use std::path::PathBuf;

const MAX_UNDO_LEVELS: usize = 256;

#[derive(Debug, Clone)]
pub enum UndoRecord {
    Rename { from: PathBuf, to: PathBuf },
    CreateDir { path: PathBuf },
    CreateFile { path: PathBuf },
    Move { pairs: Vec<(PathBuf, PathBuf)> },
    Copy { created: Vec<PathBuf> },
}

pub struct UndoStack {
    undo: Vec<UndoRecord>,
    redo: Vec<UndoRecord>,
}

impl UndoStack {
    pub fn new() -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    pub fn push(&mut self, record: UndoRecord) {
        self.redo.clear();
        if self.undo.len() >= MAX_UNDO_LEVELS {
            self.undo.remove(0);
        }
        self.undo.push(record);
    }

    pub fn undo(&mut self) -> Result<Option<String>, String> {
        let Some(rec) = self.undo.pop() else {
            return Ok(None);
        };
        let desc = match &rec {
            UndoRecord::Rename { from, to } => {
                fs::rename(to, from).map_err(|e| e.to_string())?;
                format!("Undo Rename: {}", from.display())
            }
            UndoRecord::CreateDir { path } => {
                fs::remove_dir(path).map_err(|e| e.to_string())?;
                format!("Undo New Folder: {}", path.display())
            }
            UndoRecord::CreateFile { path } => {
                fs::remove_file(path).map_err(|e| e.to_string())?;
                format!("Undo New File: {}", path.display())
            }
            UndoRecord::Move { pairs } => {
                for (src, dst) in pairs.iter().rev() {
                    fs::rename(dst, src).map_err(|e| e.to_string())?;
                }
                format!("Undo Move ({} items)", pairs.len())
            }
            UndoRecord::Copy { created } => {
                for p in created.iter().rev() {
                    if p.is_dir() {
                        let _ = fs::remove_dir_all(p);
                    } else {
                        let _ = fs::remove_file(p);
                    }
                }
                format!("Undo Copy ({} items)", created.len())
            }
        };
        self.redo.push(rec);
        Ok(Some(desc))
    }

    pub fn redo(&mut self) -> Result<Option<String>, String> {
        let Some(rec) = self.redo.pop() else {
            return Ok(None);
        };
        let desc = match &rec {
            UndoRecord::Rename { from, to } => {
                fs::rename(from, to).map_err(|e| e.to_string())?;
                format!("Redo Rename: {}", to.display())
            }
            UndoRecord::CreateDir { path } => {
                fs::create_dir_all(path).map_err(|e| e.to_string())?;
                format!("Redo New Folder: {}", path.display())
            }
            UndoRecord::CreateFile { path } => {
                fs::write(path, b"").map_err(|e| e.to_string())?;
                format!("Redo New File: {}", path.display())
            }
            UndoRecord::Move { pairs } => {
                for (src, dst) in pairs {
                    fs::rename(src, dst).map_err(|e| e.to_string())?;
                }
                format!("Redo Move ({} items)", pairs.len())
            }
            UndoRecord::Copy { .. } => "Redo Copy (re-copy not cached)".to_string(),
        };
        self.undo.push(rec);
        Ok(Some(desc))
    }
}
