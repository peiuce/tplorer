use crate::config::{SortColumn, SortDirection};
use crate::fs::FileEntry;
use rayon::prelude::*;
use regex::Regex;
use std::cmp::Ordering;

/// Fast natural string comparison (`img2` < `img10`), case-insensitive on ASCII.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    let (mut i, mut j) = (0usize, 0usize);

    while i < ab.len() && j < bb.len() {
        let ca = ab[i];
        let cb = bb[j];

        if ca.is_ascii_digit() && cb.is_ascii_digit() {
            // Skip leading zeros while tracking counts
            let a_start = i;
            while i < ab.len() && ab[i] == b'0' {
                i += 1;
            }
            let a_num_start = i;
            while i < ab.len() && ab[i].is_ascii_digit() {
                i += 1;
            }
            let a_len = i - a_num_start;

            let b_start = j;
            while j < bb.len() && bb[j] == b'0' {
                j += 1;
            }
            let b_num_start = j;
            while j < bb.len() && bb[j].is_ascii_digit() {
                j += 1;
            }
            let b_len = j - b_num_start;

            if a_len != b_len {
                return a_len.cmp(&b_len);
            }
            let cmp = ab[a_num_start..i].cmp(&bb[b_num_start..j]);
            if cmp != Ordering::Equal {
                return cmp;
            }
            // Tie-break by total digit length (leading zeros)
            let a_total = i - a_start;
            let b_total = j - b_start;
            if a_total != b_total {
                return a_total.cmp(&b_total);
            }
        } else {
            let la = ca.to_ascii_lowercase();
            let lb = cb.to_ascii_lowercase();
            if la != lb {
                return la.cmp(&lb);
            }
            i += 1;
            j += 1;
        }
    }

    ab.len().cmp(&bb.len())
}

/// Converts a simple wildcard pattern (`*.rs;*.toml` or `foo*bar?`) to a case-insensitive matcher.
enum FilterMatcher {
    None,
    Substring(String),
    Regex(Regex),
    Wildcards(Vec<Regex>),
}

impl FilterMatcher {
    fn compile(query: &str) -> Self {
        let q = query.trim();
        if q.is_empty() {
            return Self::None;
        }
        // Prefix `/...` treats query as raw regex
        if let Some(rx_str) = q.strip_prefix('/') {
            if let Ok(rx) = Regex::new(&format!("(?i){}", rx_str)) {
                return Self::Regex(rx);
            }
        }
        if q.contains('*') || q.contains('?') || q.contains(';') {
            let mut rxs = Vec::new();
            for part in q.split(';').map(str::trim).filter(|s| !s.is_empty()) {
                let mut pat = String::with_capacity(part.len() * 2 + 6);
                pat.push_str("(?i)^");
                for ch in part.chars() {
                    match ch {
                        '*' => pat.push_str(".*"),
                        '?' => pat.push('.'),
                        _ => pat.push_str(&regex::escape(&ch.to_string())),
                    }
                }
                pat.push('$');
                if let Ok(rx) = Regex::new(&pat) {
                    rxs.push(rx);
                }
            }
            if !rxs.is_empty() {
                return Self::Wildcards(rxs);
            }
        }
        Self::Substring(q.to_lowercase())
    }

    #[inline]
    fn matches(&self, entry: &FileEntry) -> bool {
        match self {
            Self::None => true,
            Self::Substring(sub) => entry.name_lower.contains(sub.as_str()),
            Self::Regex(rx) => rx.is_match(&entry.name),
            Self::Wildcards(list) => list.iter().any(|rx| rx.is_match(&entry.name)),
        }
    }
}

/// Filters `entries` and returns sorted index list for zero-copy virtual list rendering.
pub fn apply_filter_and_sort(
    entries: &[FileEntry],
    show_hidden: bool,
    show_system: bool,
    live_filter: &str,
    sort_col: SortColumn,
    sort_dir: SortDirection,
    folders_first: bool,
) -> Vec<usize> {
    let matcher = FilterMatcher::compile(live_filter);

    let mut indices: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter_map(|(idx, e)| {
            if !show_hidden && e.is_hidden() {
                return None;
            }
            if !show_system && e.is_system() {
                return None;
            }
            if !matcher.matches(e) {
                return None;
            }
            Some(idx)
        })
        .collect();

    let cmp_fn = |&ia: &usize, &ib: &usize| -> Ordering {
        let a = &entries[ia];
        let b = &entries[ib];

        // When sorting by Modified, always mix folders and files purely by Modified timestamp
        if folders_first && sort_col != SortColumn::Modified {
            match (a.is_dir(), b.is_dir()) {
                (true, false) => return Ordering::Less,
                (false, true) => return Ordering::Greater,
                _ => {}
            }
        }

        let ord = match sort_col {
            SortColumn::Name => natural_cmp(&a.name, &b.name),
            SortColumn::Size => a
                .size
                .cmp(&b.size)
                .then_with(|| natural_cmp(&a.name, &b.name)),
            SortColumn::Extension => a
                .extension_lower()
                .cmp(b.extension_lower())
                .then_with(|| natural_cmp(&a.name, &b.name)),
            SortColumn::Age => b
                .created
                .cmp(&a.created)
                .then_with(|| natural_cmp(&a.name, &b.name)),
            SortColumn::Modified => a
                .modified
                .cmp(&b.modified)
                .then_with(|| natural_cmp(&a.name, &b.name)),
            SortColumn::Created => a
                .created
                .cmp(&b.created)
                .then_with(|| natural_cmp(&a.name, &b.name)),
        };

        match sort_dir {
            SortDirection::Asc => ord,
            SortDirection::Desc => ord.reverse(),
        }
    };

    // Use rayon parallel sort for large directories (> 2048 items)
    if indices.len() > 2048 {
        indices.par_sort_unstable_by(cmp_fn);
    } else {
        indices.sort_unstable_by(cmp_fn);
    }

    indices
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_natural_cmp() {
        assert_eq!(natural_cmp("img2.png", "img10.png"), Ordering::Less);
        assert_eq!(natural_cmp("File_01", "file_1"), Ordering::Greater);
        assert_eq!(natural_cmp("abc", "ABC"), Ordering::Equal);
    }

    #[test]
    fn test_modified_mixes_folders_and_files() {
        use crate::fs::entry::ATTR_DIRECTORY;
        let entries = vec![
            FileEntry::new("old_dir".into(), 0, 100, 100, ATTR_DIRECTORY, None),
            FileEntry::new("newest_file.txt".into(), 10, 300, 300, 0, None),
            FileEntry::new("mid_dir".into(), 0, 200, 200, ATTR_DIRECTORY, None),
        ];
        // Even with folders_first = true, Modified sort mixes folders & files strictly by modified time
        let sorted = apply_filter_and_sort(
            &entries,
            true,
            true,
            "",
            SortColumn::Modified,
            SortDirection::Desc,
            true,
        );
        let names: Vec<&str> = sorted.iter().map(|&i| entries[i].name.as_str()).collect();
        assert_eq!(names, vec!["newest_file.txt", "mid_dir", "old_dir"]);

        // Name sort still honors folders_first = true
        let by_name = apply_filter_and_sort(
            &entries,
            true,
            true,
            "",
            SortColumn::Name,
            SortDirection::Asc,
            true,
        );
        let name_order: Vec<&str> = by_name.iter().map(|&i| entries[i].name.as_str()).collect();
        assert_eq!(name_order, vec!["mid_dir", "old_dir", "newest_file.txt"]);
    }
}
