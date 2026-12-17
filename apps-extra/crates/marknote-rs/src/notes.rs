// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use rustma_extra_common::util::{format_system_time, home_dir};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Clone, Debug)]
pub struct NotebookEntry {
    pub name: String,
    pub path: Option<PathBuf>, // None = All Notes
    pub count: usize,
}

#[derive(Clone, Debug)]
pub struct NoteEntry {
    pub path: PathBuf,
    pub title: String,
    pub notebook: String,
    pub snippet: String,
    pub content: String,
    pub modified_secs: u64,
    pub modified_text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MdBlockKind {
    H1,
    H2,
    H3,
    Paragraph,
    Bullet,
    ChecklistUnchecked,
    ChecklistChecked,
    Code,
    Quote,
    Rule,
}

impl MdBlockKind {
    pub fn as_i32(self) -> i32 {
        match self {
            MdBlockKind::H1 => 1,
            MdBlockKind::H2 => 2,
            MdBlockKind::H3 => 3,
            MdBlockKind::Paragraph => 0,
            MdBlockKind::Bullet => 4,
            MdBlockKind::ChecklistUnchecked => 5,
            MdBlockKind::ChecklistChecked => 6,
            MdBlockKind::Code => 7,
            MdBlockKind::Quote => 8,
            MdBlockKind::Rule => 9,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MdBlock {
    pub kind: MdBlockKind,
    pub text: String,
    /// Line index in the raw markdown source (used to toggle checkboxes live).
    pub source_line: usize,
}

pub fn notes_root() -> PathBuf {
    home_dir().join("Notes")
}

pub fn sanitize_filename(title: &str) -> String {
    let cleaned: String = title
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            _ => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "Untitled Note".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn extract_snippet(markdown: &str) -> String {
    let mut lines = Vec::new();
    for raw in markdown.lines() {
        let s = raw.trim();
        if s.is_empty() || s.starts_with("```") || s == "---" || s == "***" {
            continue;
        }
        let cleaned = s
            .trim_start_matches('#')
            .trim_start_matches('>')
            .trim()
            .trim_start_matches("- [ ] ")
            .trim_start_matches("- [x] ")
            .trim_start_matches("- [X] ")
            .trim_start_matches("- ")
            .trim_start_matches("* ")
            .replace("**", "")
            .replace("__", "")
            .replace('`', "");
        if !cleaned.is_empty() {
            lines.push(cleaned);
            if lines.len() >= 2 {
                break;
            }
        }
    }
    if lines.is_empty() {
        "Empty note".to_string()
    } else {
        lines.join(" · ")
    }
}

/// Parses Markdown text into structured preview blocks (headings, bullets, checklists,
/// fenced code blocks, quotes, horizontal rules, and paragraphs).
pub fn parse_markdown(input: &str) -> Vec<MdBlock> {
    let mut blocks = Vec::new();
    let lines: Vec<&str> = input.lines().collect();
    let mut i = 0;

    while i < lines.len() {
        let raw = lines[i];
        let trimmed = raw.trim();

        if trimmed.is_empty() {
            i += 1;
            continue;
        }

        // Fenced code block
        if trimmed.starts_with("```") {
            let start_line = i;
            i += 1;
            let mut code_lines = Vec::new();
            while i < lines.len() && !lines[i].trim().starts_with("```") {
                code_lines.push(lines[i]);
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            blocks.push(MdBlock {
                kind: MdBlockKind::Code,
                text: code_lines.join("\n"),
                source_line: start_line,
            });
            continue;
        }

        // Horizontal rule
        if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            blocks.push(MdBlock {
                kind: MdBlockKind::Rule,
                text: String::new(),
                source_line: i,
            });
            i += 1;
            continue;
        }

        // Headings
        if let Some(rest) = trimmed.strip_prefix("### ") {
            blocks.push(MdBlock {
                kind: MdBlockKind::H3,
                text: strip_inline_markers(rest),
                source_line: i,
            });
            i += 1;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("## ") {
            blocks.push(MdBlock {
                kind: MdBlockKind::H2,
                text: strip_inline_markers(rest),
                source_line: i,
            });
            i += 1;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("# ") {
            blocks.push(MdBlock {
                kind: MdBlockKind::H1,
                text: strip_inline_markers(rest),
                source_line: i,
            });
            i += 1;
            continue;
        }

        // Checklists
        if let Some(rest) = trimmed
            .strip_prefix("- [ ] ")
            .or_else(|| trimmed.strip_prefix("* [ ] "))
        {
            blocks.push(MdBlock {
                kind: MdBlockKind::ChecklistUnchecked,
                text: strip_inline_markers(rest),
                source_line: i,
            });
            i += 1;
            continue;
        }
        if let Some(rest) = trimmed
            .strip_prefix("- [x] ")
            .or_else(|| trimmed.strip_prefix("- [X] "))
            .or_else(|| trimmed.strip_prefix("* [x] "))
            .or_else(|| trimmed.strip_prefix("* [X] "))
        {
            blocks.push(MdBlock {
                kind: MdBlockKind::ChecklistChecked,
                text: strip_inline_markers(rest),
                source_line: i,
            });
            i += 1;
            continue;
        }

        // Bullet list item
        if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("+ "))
        {
            blocks.push(MdBlock {
                kind: MdBlockKind::Bullet,
                text: strip_inline_markers(rest),
                source_line: i,
            });
            i += 1;
            continue;
        }

        // Blockquote
        if let Some(rest) = trimmed.strip_prefix("> ") {
            blocks.push(MdBlock {
                kind: MdBlockKind::Quote,
                text: strip_inline_markers(rest),
                source_line: i,
            });
            i += 1;
            continue;
        }

        // Paragraph (merge consecutive plain lines)
        let start_line = i;
        let mut para = vec![strip_inline_markers(trimmed)];
        i += 1;
        while i < lines.len() {
            let next = lines[i].trim();
            if next.is_empty()
                || next.starts_with('#')
                || next.starts_with("```")
                || next.starts_with("- ")
                || next.starts_with("* ")
                || next.starts_with("> ")
                || next == "---"
            {
                break;
            }
            para.push(strip_inline_markers(next));
            i += 1;
        }
        blocks.push(MdBlock {
            kind: MdBlockKind::Paragraph,
            text: para.join(" "),
            source_line: start_line,
        });
    }

    blocks
}

fn strip_inline_markers(s: &str) -> String {
    s.replace("**", "")
        .replace("__", "")
        .replace("~~", "")
        .replace('`', "")
}

/// Toggles `- [ ] ` <-> `- [x] ` on a given source line index.
pub fn toggle_checklist_line(content: &str, line_idx: usize) -> String {
    let mut lines: Vec<String> = content.lines().map(String::from).collect();
    if let Some(line) = lines.get_mut(line_idx) {
        let trimmed = line.trim_start();
        let indent_len = line.len() - trimmed.len();
        let indent = &line[..indent_len];
        if let Some(rest) = trimmed.strip_prefix("- [ ] ") {
            *line = format!("{indent}- [x] {rest}");
        } else if let Some(rest) = trimmed
            .strip_prefix("- [x] ")
            .or_else(|| trimmed.strip_prefix("- [X] "))
        {
            *line = format!("{indent}- [ ] {rest}");
        } else if let Some(rest) = trimmed.strip_prefix("* [ ] ") {
            *line = format!("{indent}* [x] {rest}");
        } else if let Some(rest) = trimmed
            .strip_prefix("* [x] ")
            .or_else(|| trimmed.strip_prefix("* [X] "))
        {
            *line = format!("{indent}* [ ] {rest}");
        }
    }
    let mut out = lines.join("\n");
    if content.ends_with('\n') {
        out.push('\n');
    }
    out
}

fn load_note_file(path: &Path, notebook: &str) -> Option<NoteEntry> {
    let meta = fs::metadata(path).ok()?;
    let modified = meta.modified().unwrap_or(UNIX_EPOCH);
    let modified_secs = modified
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let content = fs::read_to_string(path).unwrap_or_default();
    let title = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Untitled".to_string());
    let snippet = extract_snippet(&content);
    Some(NoteEntry {
        path: path.to_path_buf(),
        title,
        notebook: notebook.to_string(),
        snippet,
        content,
        modified_secs,
        modified_text: format_system_time(modified),
    })
}

pub fn scan_notes_and_notebooks() -> (Vec<NotebookEntry>, Vec<NoteEntry>) {
    let root = notes_root();
    let mut notes = Vec::new();
    let mut sub_notebooks: Vec<NotebookEntry> = Vec::new();

    if let Ok(rd) = fs::read_dir(&root) {
        for entry in rd.flatten() {
            let path = entry.path();
            let fname = entry.file_name();
            let fname_str = fname.to_string_lossy();
            if fname_str.starts_with('.') {
                continue;
            }
            if path.is_dir() {
                let nb_name = fname_str.into_owned();
                let mut nb_count = 0usize;
                if let Ok(sub_rd) = fs::read_dir(&path) {
                    for sub in sub_rd.flatten() {
                        let sp = sub.path();
                        if sp.is_file()
                            && sp
                                .extension()
                                .and_then(|e| e.to_str())
                                .map(|e| e.eq_ignore_ascii_case("md"))
                                .unwrap_or(false)
                        {
                            if let Some(note) = load_note_file(&sp, &nb_name) {
                                notes.push(note);
                                nb_count += 1;
                            }
                        }
                    }
                }
                sub_notebooks.push(NotebookEntry {
                    name: nb_name,
                    path: Some(path),
                    count: nb_count,
                });
            } else if path.is_file()
                && path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("md"))
                    .unwrap_or(false)
            {
                if let Some(note) = load_note_file(&path, "General") {
                    notes.push(note);
                }
            }
        }
    }

    notes.sort_by(|a, b| {
        b.modified_secs
            .cmp(&a.modified_secs)
            .then_with(|| a.title.cmp(&b.title))
    });
    sub_notebooks.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));

    let mut notebooks = vec![NotebookEntry {
        name: "All Notes".to_string(),
        path: None,
        count: notes.len(),
    }];
    notebooks.extend(sub_notebooks);

    (notebooks, notes)
}

pub fn create_new_note(dir: &Path) -> Result<NoteEntry, String> {
    fs::create_dir_all(dir).map_err(|e| format!("Failed to create folder: {e}"))?;
    let mut candidate = dir.join("Untitled Note.md");
    let mut n = 2usize;
    while candidate.exists() {
        candidate = dir.join(format!("Untitled Note {n}.md"));
        n += 1;
    }
    let initial = "# Untitled Note\n\n";
    fs::write(&candidate, initial).map_err(|e| format!("Failed to write note: {e}"))?;
    let nb = if dir == notes_root() {
        "General".to_string()
    } else {
        dir.file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "General".to_string())
    };
    load_note_file(&candidate, &nb).ok_or_else(|| "Failed to reload note".to_string())
}

pub fn save_note(
    current_path: &Path,
    new_title: &str,
    content: &str,
) -> Result<PathBuf, String> {
    let dir = current_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(notes_root);
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to ensure notes directory: {e}"))?;

    let safe = sanitize_filename(new_title);
    let desired = dir.join(format!("{safe}.md"));
    let final_path = if desired != current_path && !desired.exists() {
        if current_path.exists() {
            fs::rename(current_path, &desired).map_err(|e| format!("Rename failed: {e}"))?;
        }
        desired
    } else {
        current_path.to_path_buf()
    };

    fs::write(&final_path, content).map_err(|e| format!("Save failed: {e}"))?;
    Ok(final_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_markdown_blocks() {
        let md = "# Heading 1\n## Heading 2\n### Heading 3\n\nHello **world**!\n- First bullet\n- [ ] Todo item\n- [x] Done item\n> A wise quote\n---\n```rust\nlet x = 42;\n```\n";
        let blocks = parse_markdown(md);
        assert_eq!(blocks.len(), 10);
        assert_eq!(blocks[0].kind, MdBlockKind::H1);
        assert_eq!(blocks[0].text, "Heading 1");
        assert_eq!(blocks[1].kind, MdBlockKind::H2);
        assert_eq!(blocks[2].kind, MdBlockKind::H3);
        assert_eq!(blocks[3].kind, MdBlockKind::Paragraph);
        assert_eq!(blocks[3].text, "Hello world!");
        assert_eq!(blocks[4].kind, MdBlockKind::Bullet);
        assert_eq!(blocks[4].text, "First bullet");
        assert_eq!(blocks[5].kind, MdBlockKind::ChecklistUnchecked);
        assert_eq!(blocks[5].text, "Todo item");
        assert_eq!(blocks[6].kind, MdBlockKind::ChecklistChecked);
        assert_eq!(blocks[6].text, "Done item");
        assert_eq!(blocks[7].kind, MdBlockKind::Quote);
        assert_eq!(blocks[8].kind, MdBlockKind::Rule);
        assert_eq!(blocks[9].kind, MdBlockKind::Code);
        assert_eq!(blocks[9].text, "let x = 42;");
    }

    #[test]
    fn test_toggle_checklist_line() {
        let src = "# Tasks\n- [ ] Buy milk\n- [x] Walk dog\n";
        let toggled = toggle_checklist_line(src, 1);
        assert!(toggled.contains("- [x] Buy milk"));
        let toggled2 = toggle_checklist_line(&toggled, 2);
        assert!(toggled2.contains("- [ ] Walk dog"));
    }

    #[test]
    fn test_extract_snippet() {
        let md = "# Title\n\n- [ ] First task\nSecond **line**\n";
        let snip = extract_snippet(md);
        assert_eq!(snip, "Title · First task");
    }
}
