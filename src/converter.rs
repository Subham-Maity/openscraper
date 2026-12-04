//! HTML-to-Markdown conversion with main-content extraction, `srcset` selection,
//! embed normalization, and GFM table support.

use std::sync::OnceLock;

use ego_tree::NodeRef;
use scraper::{ElementRef, Html, Node, Selector};
use tracing::debug;
use url::Url;

use crate::error::ConvertError;

static TITLE_SEL: OnceLock<Result<Selector, String>> = OnceLock::new();
static BODY_SEL: OnceLock<Result<Selector, String>> = OnceLock::new();
static MAIN_SEL: OnceLock<Result<Selector, String>> = OnceLock::new();
static TR_SEL: OnceLock<Result<Selector, String>> = OnceLock::new();
static CELL_SEL: OnceLock<Result<Selector, String>> = OnceLock::new();

fn compile_selector(
    cell: &OnceLock<Result<Selector, String>>,
    pattern: &'static str,
) -> Result<&Selector, ConvertError> {
    let res = cell.get_or_init(|| Selector::parse(pattern).map_err(|err| format!("{err:?}")));
    res.as_ref()
        .map_err(|reason| ConvertError::InvalidSelector {
            selector: pattern,
            reason: reason.clone(),
        })
}

/// Accumulates formatted Markdown text while normalizing blank lines and spacing.
#[derive(Debug, Default)]
pub struct Md {
    buf: String,
    in_pre: bool,
    list_depth: usize,
    blockquote_depth: usize,
}

impl Md {
    /// Creates an empty Markdown builder.
    pub fn new() -> Self {
        Self::default()
    }

    /// Ensures the buffer ends with a single newline (unless empty).
    pub fn ensure_newline(&mut self) {
        if !self.buf.is_empty() && !self.buf.ends_with('\n') {
            self.buf.push('\n');
        }
    }

    /// Ensures the buffer ends with a blank line (`\n\n`) when non-empty.
    pub fn ensure_blank_line(&mut self) {
        if self.buf.is_empty() {
            return;
        }
        if self.buf.ends_with("\n\n") {
            return;
        }
        if self.buf.ends_with('\n') {
            self.buf.push('\n');
        } else {
            self.buf.push_str("\n\n");
        }
    }

    /// Appends raw text verbatim (used inside `<pre>` blocks).
    pub fn push_raw(&mut self, text: &str) {
        self.buf.push_str(text);
    }

    /// Appends inline text, normalizing boundary spaces.
    pub fn push_inline(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if self.buf.ends_with('\n') && self.blockquote_depth > 0 {
            for _ in 0..self.blockquote_depth {
                self.buf.push_str("> ");
            }
        }
        self.buf.push_str(text);
    }

    /// Appends a standalone line/block, ensuring a trailing newline.
    pub fn push_line(&mut self, line: &str) {
        self.ensure_newline();
        if self.blockquote_depth > 0 {
            for _ in 0..self.blockquote_depth {
                self.buf.push_str("> ");
            }
        }
        self.buf.push_str(line);
        self.buf.push('\n');
    }

    /// Finalizes and returns the normalized Markdown string.
    pub fn finish(self) -> String {
        let mut out = String::with_capacity(self.buf.len());
        let mut consecutive_empty = 0usize;

        for line in self.buf.lines() {
            let trimmed_end = line.trim_end();
            if trimmed_end.is_empty() {
                consecutive_empty += 1;
                if consecutive_empty <= 1 && !out.is_empty() {
                    out.push('\n');
                }
            } else {
                consecutive_empty = 0;
                out.push_str(trimmed_end);
                out.push('\n');
            }
        }

        out.trim().to_string()
    }
}

/// Converts an HTML document into clean Markdown, resolving relative URLs
/// against `base`. When `main_only` is `true`, prefers `<main>` / `<article>`
/// content and skips navigation/footer/aside chrome.
pub fn html_to_markdown(html: &str, base: &str, main_only: bool) -> Result<String, ConvertError> {
    let base_url = Url::parse(base)?;
    let doc = Html::parse_document(html);

    let title_sel = compile_selector(&TITLE_SEL, "title")?;
    let body_sel = compile_selector(&BODY_SEL, "body")?;
    let main_sel = compile_selector(
        &MAIN_SEL,
        "main, article, [role=\"main\"], .post-content, .article-content, .entry-content, #content, #main",
    )?;
    let tr_sel = compile_selector(&TR_SEL, "tr")?;
    let cell_sel = compile_selector(&CELL_SEL, "th, td")?;

    let mut md = Md::new();

    if let Some(title_el) = doc.select(title_sel).next() {
        let title = one_line(&title_el.text().collect::<String>());
        if !title.is_empty() {
            md.push_line(&format!("# {title}"));
            md.ensure_blank_line();
        }
    }

    let root = if main_only {
        doc.select(main_sel)
            .max_by_key(|el| text_len(*el))
            .filter(|el| text_len(*el) > 0)
            .or_else(|| doc.select(body_sel).next())
            .unwrap_or_else(|| doc.root_element())
    } else {
        doc.select(body_sel)
            .next()
            .unwrap_or_else(|| doc.root_element())
    };

    let ctx = WalkContext {
        base_url: &base_url,
        main_only,
        tr_sel,
        cell_sel,
    };

    for child in root.children() {
        walk_node(child, &mut md, &ctx);
    }

    let result = md.finish();
    debug!(
        chars = result.len(),
        main_only, "converted HTML to Markdown"
    );
    Ok(result)
}

struct WalkContext<'a> {
    base_url: &'a Url,
    main_only: bool,
    tr_sel: &'a Selector,
    cell_sel: &'a Selector,
}

fn walk_node(node: NodeRef<'_, Node>, md: &mut Md, ctx: &WalkContext<'_>) {
    match node.value() {
        Node::Text(text) => {
            if md.in_pre {
                md.push_raw(&text.text);
                return;
            }
            let collapsed = collapse_inline_ws(&text.text);
            if collapsed == " " {
                if !md.buf.is_empty() && !md.buf.ends_with([' ', '\n']) {
                    md.push_inline(" ");
                }
            } else if !collapsed.is_empty() {
                md.push_inline(&collapsed);
            }
        }
        Node::Element(el) => {
            let tag = el.name();
            if is_ignored_tag(tag, ctx.main_only) {
                return;
            }

            let Some(el_ref) = ElementRef::wrap(node) else {
                return;
            };

            match tag {
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                    let level = tag
                        .strip_prefix('h')
                        .and_then(|n| n.parse::<usize>().ok())
                        .unwrap_or(1);
                    let heading = one_line(&collect_inline_text(el_ref, ctx));
                    if !heading.is_empty() {
                        md.ensure_blank_line();
                        md.push_line(&format!("{} {heading}", "#".repeat(level)));
                        md.ensure_blank_line();
                    }
                }
                "p" => {
                    md.ensure_blank_line();
                    for child in node.children() {
                        walk_node(child, md, ctx);
                    }
                    md.ensure_blank_line();
                }
                "br" => {
                    if md.in_pre {
                        md.push_raw("\n");
                    } else {
                        md.push_inline("  \n");
                    }
                }
                "hr" => {
                    md.ensure_blank_line();
                    md.push_line("---");
                    md.ensure_blank_line();
                }
                "blockquote" => {
                    md.ensure_blank_line();
                    md.blockquote_depth += 1;
                    for child in node.children() {
                        walk_node(child, md, ctx);
                    }
                    md.blockquote_depth -= 1;
                    md.ensure_blank_line();
                }
                "pre" => {
                    md.ensure_blank_line();
                    let lang = detect_code_lang(el_ref);
                    md.push_line(&format!("```{lang}"));
                    md.in_pre = true;
                    let code_text = el_ref.text().collect::<String>();
                    md.push_raw(code_text.trim_matches('\n'));
                    md.in_pre = false;
                    md.ensure_newline();
                    md.push_line("```");
                    md.ensure_blank_line();
                }
                "code" => {
                    if md.in_pre {
                        for child in node.children() {
                            walk_node(child, md, ctx);
                        }
                    } else {
                        let code = one_line(&el_ref.text().collect::<String>());
                        if !code.is_empty() {
                            let fence = if code.contains('`') { "``" } else { "`" };
                            md.push_inline(&format!("{fence}{code}{fence}"));
                        }
                    }
                }
                "strong" | "b" => {
                    let inner = collect_inline_text(el_ref, ctx);
                    let trimmed = inner.trim();
                    if !trimmed.is_empty() {
                        md.push_inline(&format!("**{trimmed}**"));
                    }
                }
                "em" | "i" => {
                    let inner = collect_inline_text(el_ref, ctx);
                    let trimmed = inner.trim();
                    if !trimmed.is_empty() {
                        md.push_inline(&format!("*{trimmed}*"));
                    }
                }
                "del" | "s" => {
                    let inner = collect_inline_text(el_ref, ctx);
                    let trimmed = inner.trim();
                    if !trimmed.is_empty() {
                        md.push_inline(&format!("~~{trimmed}~~"));
                    }
                }
                "a" => {
                    let text = one_line(&collect_inline_text(el_ref, ctx));
                    let href = el.attr("href").map(str::trim).unwrap_or("");
                    if href.is_empty() || href.starts_with("javascript:") {
                        if !text.is_empty() {
                            md.push_inline(&text);
                        }
                    } else {
                        let resolved = resolve_url(ctx.base_url, href);
                        let label = if text.is_empty() {
                            resolved.as_str()
                        } else {
                            text.as_str()
                        };
                        md.push_inline(&format!("[{label}]({resolved})"));
                    }
                }
                "img" => {
                    let alt = one_line(el.attr("alt").unwrap_or(""));
                    let src = el
                        .attr("srcset")
                        .and_then(best_from_srcset)
                        .or_else(|| el.attr("data-src"))
                        .or_else(|| el.attr("data-lazy-src"))
                        .or_else(|| el.attr("src"))
                        .map(str::trim)
                        .unwrap_or("");

                    if !src.is_empty() && !src.starts_with("data:") {
                        let resolved = resolve_url(ctx.base_url, src);
                        md.push_inline(&format!("![{alt}]({resolved})"));
                    }
                }
                "iframe" => {
                    let src = el.attr("src").map(str::trim).unwrap_or("");
                    if !src.is_empty() {
                        let normalized = normalize_embed(src);
                        let resolved = resolve_url(ctx.base_url, &normalized);
                        md.ensure_blank_line();
                        md.push_line(&format!("[Embedded media]({resolved})"));
                        md.ensure_blank_line();
                    }
                }
                "ul" | "ol" => {
                    let ordered = tag == "ol";
                    if md.list_depth == 0 {
                        md.ensure_blank_line();
                    }
                    md.list_depth += 1;
                    let mut index = 1usize;
                    for child in node.children() {
                        if let Some(child_el) = ElementRef::wrap(child) {
                            if child_el.value().name() == "li" {
                                render_list_item(child_el, md, ctx, ordered, index);
                                index += 1;
                            }
                        }
                    }
                    md.list_depth -= 1;
                    if md.list_depth == 0 {
                        md.ensure_blank_line();
                    }
                }
                "table" => {
                    render_table(el_ref, md, ctx);
                }
                _ => {
                    for child in node.children() {
                        walk_node(child, md, ctx);
                    }
                }
            }
        }
        _ => {}
    }
}

fn render_list_item(
    el: ElementRef<'_>,
    md: &mut Md,
    ctx: &WalkContext<'_>,
    ordered: bool,
    index: usize,
) {
    let indent = "  ".repeat(md.list_depth.saturating_sub(1));
    let marker = if ordered {
        format!("{indent}{index}. ")
    } else {
        format!("{indent}- ")
    };

    md.ensure_newline();
    md.push_inline(&marker);

    for child in el.children() {
        if let Some(child_el) = ElementRef::wrap(child) {
            let name = child_el.value().name();
            if name == "ul" || name == "ol" {
                md.ensure_newline();
            }
        }
        walk_node(child, md, ctx);
    }
    md.ensure_newline();
}

fn render_table(table: ElementRef<'_>, md: &mut Md, ctx: &WalkContext<'_>) {
    let mut rows: Vec<Vec<String>> = Vec::new();
    for tr in table.select(ctx.tr_sel) {
        let cells: Vec<String> = tr
            .select(ctx.cell_sel)
            .map(|cell| one_line(&collect_inline_text(cell, ctx)).replace('|', "\\|"))
            .collect();
        if !cells.is_empty() {
            rows.push(cells);
        }
    }

    let max_cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    if max_cols == 0 {
        return;
    }

    md.ensure_blank_line();
    for (row_idx, row) in rows.iter().enumerate() {
        let mut padded = row.clone();
        padded.resize(max_cols, String::new());
        md.push_line(&format!("| {} |", padded.join(" | ")));
        if row_idx == 0 {
            let sep = vec!["---"; max_cols].join(" | ");
            md.push_line(&format!("| {sep} |"));
        }
    }
    md.ensure_blank_line();
}

fn collect_inline_text(el: ElementRef<'_>, ctx: &WalkContext<'_>) -> String {
    let mut sub = Md::new();
    for child in el.children() {
        walk_node(child, &mut sub, ctx);
    }
    sub.buf
}

fn is_ignored_tag(tag: &str, main_only: bool) -> bool {
    let always_ignored = matches!(
        tag,
        "script" | "style" | "noscript" | "svg" | "template" | "head" | "meta" | "link"
    );
    if always_ignored {
        return true;
    }
    if main_only {
        return matches!(tag, "nav" | "footer" | "aside");
    }
    false
}

fn detect_code_lang(pre: ElementRef<'_>) -> String {
    let mut candidates = vec![pre];
    for child in pre.children() {
        if let Some(child_el) = ElementRef::wrap(child) {
            if child_el.value().name() == "code" {
                candidates.push(child_el);
            }
        }
    }

    for el in candidates {
        if let Some(classes) = el.value().attr("class") {
            for cls in classes.split_whitespace() {
                if let Some(lang) = cls
                    .strip_prefix("language-")
                    .or_else(|| cls.strip_prefix("lang-"))
                {
                    if !lang.is_empty() {
                        return lang.to_string();
                    }
                }
            }
        }
    }

    String::new()
}

fn resolve_url(base: &Url, raw: &str) -> String {
    base.join(raw)
        .map(|u| u.to_string())
        .unwrap_or_else(|_| raw.to_string())
}

fn collapse_inline_ws(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_ws = false;
    for ch in input.chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(ch);
            prev_ws = false;
        }
    }
    out
}

/// Selects the highest-resolution candidate URL from an HTML `srcset` attribute.
pub fn best_from_srcset(srcset: &str) -> Option<&str> {
    let mut best_url: Option<&str> = None;
    let mut best_score: f64 = -1.0;

    for entry in srcset.split(',') {
        let mut parts = entry.split_whitespace();
        let Some(url) = parts.next() else {
            continue;
        };
        if url.is_empty() {
            continue;
        }

        let score = parts
            .next()
            .and_then(|desc| {
                if let Some(w) = desc.strip_suffix('w') {
                    w.parse::<f64>().ok()
                } else if let Some(x) = desc.strip_suffix('x') {
                    x.parse::<f64>().ok().map(|v| v * 1000.0)
                } else {
                    None
                }
            })
            .unwrap_or(0.0);

        if score >= best_score {
            best_score = score;
            best_url = Some(url);
        }
    }

    best_url
}

/// Normalizes common video embed URLs (YouTube, Vimeo) to canonical watch URLs.
pub fn normalize_embed(src: &str) -> String {
    let normalized_scheme = if src.starts_with("//") {
        format!("https:{src}")
    } else {
        src.to_string()
    };

    let Ok(parsed) = Url::parse(&normalized_scheme) else {
        return normalized_scheme;
    };

    let host = parsed.host_str().unwrap_or("");
    let path = parsed.path().trim_matches('/');

    if host.contains("youtube.com") || host.contains("youtube-nocookie.com") {
        if let Some(id) = path.strip_prefix("embed/") {
            let video_id = id.split('/').next().unwrap_or(id);
            if !video_id.is_empty() {
                return format!("https://www.youtube.com/watch?v={video_id}");
            }
        }
    }

    if host == "player.vimeo.com" {
        if let Some(id) = path.strip_prefix("video/") {
            let video_id = id.split('/').next().unwrap_or(id);
            if !video_id.is_empty() {
                return format!("https://vimeo.com/{video_id}");
            }
        }
    }

    normalized_scheme
}

/// Returns the non-whitespace character count of an element's text content.
pub fn text_len(el: ElementRef<'_>) -> usize {
    el.text()
        .flat_map(str::chars)
        .filter(|c| !c.is_whitespace())
        .count()
}

/// Collapses all whitespace runs into single spaces and trims leading/trailing whitespace.
pub fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_line_collapses_whitespace() {
        assert_eq!(one_line("  hello \n\t  world  "), "hello world");
        assert_eq!(one_line("   "), "");
    }

    #[test]
    fn best_from_srcset_picks_largest_descriptor() {
        let srcset = "img-400.jpg 400w, img-1200.jpg 1200w, img-800.jpg 800w";
        assert_eq!(best_from_srcset(srcset), Some("img-1200.jpg"));

        let density = "icon.png 1x, icon@2x.png 2x";
        assert_eq!(best_from_srcset(density), Some("icon@2x.png"));

        assert_eq!(best_from_srcset(""), None);
    }

    #[test]
    fn normalize_embed_converts_youtube_and_vimeo() {
        assert_eq!(
            normalize_embed("https://www.youtube.com/embed/dQw4w9WgXcQ?rel=0"),
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ"
        );
        assert_eq!(
            normalize_embed("//player.vimeo.com/video/123456"),
            "https://vimeo.com/123456"
        );
        assert_eq!(
            normalize_embed("https://example.com/embed"),
            "https://example.com/embed"
        );
    }

    #[test]
    fn html_to_markdown_extracts_main_and_formats_elements() {
        let html = r#"
            <html>
                <head><title>Test Page</title></head>
                <body>
                    <nav><a href="/home">Home</a></nav>
                    <main>
                        <h2>Intro</h2>
                        <p>Read <a href="/docs">the docs</a> and <strong>enjoy</strong>.</p>
                        <pre><code class="language-rust">fn main() {}</code></pre>
                        <ul><li>First</li><li>Second</li></ul>
                        <table>
                            <tr><th>Col A</th><th>Col B</th></tr>
                            <tr><td>1</td><td>2</td></tr>
                        </table>
                    </main>
                    <footer>Copyright 2026</footer>
                </body>
            </html>
        "#;

        let md = html_to_markdown(html, "https://example.com/blog/post", true).unwrap();
        assert!(md.contains("# Test Page"));
        assert!(md.contains("## Intro"));
        assert!(md.contains("[the docs](https://example.com/docs)"));
        assert!(md.contains("**enjoy**"));
        assert!(md.contains("```rust\nfn main() {}\n```"));
        assert!(md.contains("- First\n- Second"));
        assert!(md.contains("| Col A | Col B |\n| --- | --- |\n| 1 | 2 |"));
        assert!(!md.contains("Home"));
        assert!(!md.contains("Copyright 2026"));
    }

    #[test]
    fn html_to_markdown_rejects_invalid_base_url() {
        let res = html_to_markdown("<p>hi</p>", "not a url", true);
        assert!(matches!(res, Err(ConvertError::InvalidBaseUrl(_))));
    }
}
