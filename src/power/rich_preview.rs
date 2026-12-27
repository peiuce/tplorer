/// Ultra-fast (< 1 ms, zero external deps) Markdown & HTML block parser for Direct2D/DirectWrite rendering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StyledBlock {
    H1(String),
    H2(String),
    H3(String),
    Paragraph(String),
    Bullet(String),
    Quote(String),
    CodeLine(String),
    Rule,
}

pub fn is_markdown_ext(ext_lower: &str) -> bool {
    matches!(ext_lower, "md" | "markdown" | "mdown" | "mdx")
}

pub fn is_html_ext(ext_lower: &str) -> bool {
    matches!(ext_lower, "html" | "htm" | "xhtml")
}

pub fn parse_markdown(input: &str) -> Vec<StyledBlock> {
    let mut blocks = Vec::with_capacity(64);
    let mut in_code = false;

    for raw_line in input.lines().take(400) {
        let trimmed = raw_line.trim();
        if trimmed.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            blocks.push(StyledBlock::CodeLine(raw_line.to_string()));
            continue;
        }
        if trimmed.is_empty() {
            continue;
        }
        if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            blocks.push(StyledBlock::Rule);
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("### ") {
            blocks.push(StyledBlock::H3(clean_md_inline(rest)));
        } else if let Some(rest) = trimmed.strip_prefix("## ") {
            blocks.push(StyledBlock::H2(clean_md_inline(rest)));
        } else if let Some(rest) = trimmed.strip_prefix("# ") {
            blocks.push(StyledBlock::H1(clean_md_inline(rest)));
        } else if let Some(rest) = trimmed.strip_prefix("> ") {
            blocks.push(StyledBlock::Quote(clean_md_inline(rest)));
        } else if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("+ "))
        {
            blocks.push(StyledBlock::Bullet(clean_md_inline(rest)));
        } else {
            blocks.push(StyledBlock::Paragraph(clean_md_inline(trimmed)));
        }
    }
    blocks
}

fn clean_md_inline(s: &str) -> String {
    // Strip common inline markdown markers (`**`, `__`, `` ` ``) cleanly for crisp native typography
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '*' && chars.peek() == Some(&'*') {
            chars.next();
            continue;
        }
        if c == '_' && chars.peek() == Some(&'_') {
            chars.next();
            continue;
        }
        if c == '`' {
            continue;
        }
        out.push(c);
    }
    out
}

pub fn parse_html(input: &str) -> Vec<StyledBlock> {
    // Strip <script>...</script> and <style>...</style> blocks first
    let cleaned = strip_tag_block(&strip_tag_block(input, "script"), "style");
    let mut blocks = Vec::with_capacity(64);
    let mut current_tag = String::new();
    let mut text_buf = String::new();
    let mut active_kind = "p";
    let mut in_tag = false;

    let flush = |kind: &str, buf: &mut String, out: &mut Vec<StyledBlock>| {
        let decoded = decode_html_entities(buf.trim());
        buf.clear();
        if decoded.is_empty() {
            return;
        }
        match kind {
            "h1" | "title" => out.push(StyledBlock::H1(decoded)),
            "h2" => out.push(StyledBlock::H2(decoded)),
            "h3" | "h4" => out.push(StyledBlock::H3(decoded)),
            "li" => out.push(StyledBlock::Bullet(decoded)),
            "blockquote" => out.push(StyledBlock::Quote(decoded)),
            "pre" | "code" => {
                for l in decoded.lines().take(40) {
                    out.push(StyledBlock::CodeLine(l.to_string()));
                }
            }
            _ => out.push(StyledBlock::Paragraph(decoded)),
        }
    };

    for ch in cleaned.chars().take(65_536) {
        if ch == '<' {
            in_tag = true;
            current_tag.clear();
        } else if ch == '>' && in_tag {
            in_tag = false;
            let tag_l = current_tag
                .trim()
                .split_whitespace()
                .next()
                .unwrap_or("")
                .to_lowercase();
            if tag_l == "hr" || tag_l == "hr/" {
                flush(active_kind, &mut text_buf, &mut blocks);
                blocks.push(StyledBlock::Rule);
            } else if tag_l == "br" || tag_l == "br/" {
                text_buf.push('\n');
            } else if tag_l.starts_with('/') {
                flush(active_kind, &mut text_buf, &mut blocks);
                active_kind = "p";
            } else if matches!(
                tag_l.as_str(),
                "h1" | "h2" | "h3" | "h4" | "title" | "p" | "li" | "div" | "blockquote" | "pre" | "tr"
            ) {
                flush(active_kind, &mut text_buf, &mut blocks);
                active_kind = match tag_l.as_str() {
                    "h1" => "h1",
                    "title" => "title",
                    "h2" => "h2",
                    "h3" | "h4" => "h3",
                    "li" => "li",
                    "blockquote" => "blockquote",
                    "pre" => "pre",
                    _ => "p",
                };
            }
            if blocks.len() >= 300 {
                break;
            }
        } else if in_tag {
            current_tag.push(ch);
        } else if ch == '\r' || ch == '\n' || ch == '\t' {
            if !text_buf.ends_with(' ') && !text_buf.is_empty() {
                text_buf.push(' ');
            }
        } else {
            text_buf.push(ch);
        }
    }
    flush(active_kind, &mut text_buf, &mut blocks);
    blocks
}

fn strip_tag_block(input: &str, tag: &str) -> String {
    // Use to_ascii_lowercase() so UTF-8 byte offsets stay 1:1 identical with `input`!
    let lower = input.to_ascii_lowercase();
    let open = format!("<{}", tag);
    let close = format!("</{}>", tag);
    let mut out = String::with_capacity(input.len());
    let mut pos = 0;
    while let Some(rel_start) = lower[pos..].find(&open) {
        let start = pos + rel_start;
        out.push_str(&input[pos..start]);
        if let Some(rel_end) = lower[start..].find(&close) {
            pos = start + rel_end + close.len();
        } else {
            pos = input.len();
            break;
        }
    }
    if pos < input.len() {
        out.push_str(&input[pos..]);
    }
    out
}

fn decode_html_entities(s: &str) -> String {
    s.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
}

/// Converts a Markdown file into a clean standalone HTML document for on-demand full browser view (`W` in Quick Peek).
pub fn markdown_to_standalone_html(title: &str, md: &str, dark: bool) -> String {
    let blocks = parse_markdown(md);
    let (bg, fg, card, accent) = if dark {
        ("#18181b", "#f4f4f5", "#232329", "#60a5fa")
    } else {
        ("#ffffff", "#111827", "#f3f4f6", "#2563eb")
    };
    let mut html = format!(
        "<!doctype html><html><head><meta charset='utf-8'><title>{}</title><style>\
        body{{font-family:'Segoe UI',sans-serif;max-width:860px;margin:32px auto;padding:0 24px;\
        background:{};color:{};line-height:1.65}}h1,h2,h3{{color:{}}}\
        pre{{background:{};padding:12px 16px;border-radius:8px;overflow-x:auto;font-family:Consolas,monospace}}\
        blockquote{{border-left:4px solid {};margin:12px 0;padding:4px 16px;opacity:.85}}\
        hr{{border:none;border-top:1px solid #444;margin:20px 0}}</style></head><body>",
        title, bg, fg, accent, card, accent
    );
    let mut in_pre = false;
    for b in blocks {
        if !matches!(b, StyledBlock::CodeLine(_)) && in_pre {
            html.push_str("</pre>");
            in_pre = false;
        }
        match b {
            StyledBlock::H1(t) => html.push_str(&format!("<h1>{}</h1>", escape_html(&t))),
            StyledBlock::H2(t) => html.push_str(&format!("<h2>{}</h2>", escape_html(&t))),
            StyledBlock::H3(t) => html.push_str(&format!("<h3>{}</h3>", escape_html(&t))),
            StyledBlock::Paragraph(t) => html.push_str(&format!("<p>{}</p>", escape_html(&t))),
            StyledBlock::Bullet(t) => html.push_str(&format!("<ul><li>{}</li></ul>", escape_html(&t))),
            StyledBlock::Quote(t) => html.push_str(&format!("<blockquote>{}</blockquote>", escape_html(&t))),
            StyledBlock::CodeLine(t) => {
                if !in_pre {
                    html.push_str("<pre>");
                    in_pre = true;
                }
                html.push_str(&escape_html(&t));
                html.push('\n');
            }
            StyledBlock::Rule => html.push_str("<hr/>"),
        }
    }
    if in_pre {
        html.push_str("</pre>");
    }
    html.push_str("</body></html>");
    html
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_markdown_and_html_parsers() {
        let md = parse_markdown("# Hello\n- item **one**\n> quote\n```\nlet x = 1;\n```");
        assert_eq!(md[0], StyledBlock::H1("Hello".into()));
        assert_eq!(md[1], StyledBlock::Bullet("item one".into()));
        assert_eq!(md[2], StyledBlock::Quote("quote".into()));
        assert_eq!(md[3], StyledBlock::CodeLine("let x = 1;".into()));

        let h = parse_html("<html><head><style>x{}</style></head><body><h1>Title</h1><p>A &amp; B</p></body></html>");
        assert_eq!(h[0], StyledBlock::H1("Title".into()));
        assert_eq!(h[1], StyledBlock::Paragraph("A & B".into()));
    }
}
