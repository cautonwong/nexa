//! Zero-WebView native Rust HTML email sanitizer, remote tracking-pixel blocker,
//! and semantic block renderer (zero browser kernel, zero JS execution).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RenderedBlockKind {
    Heading,
    Paragraph,
    Quote,
    ListItem,
    Link,
    BlockedImage,
    CodeBlock,
    TableHeaderRow,
    TableRow,
    Divider,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenderedBlock {
    pub kind: RenderedBlockKind,
    pub text: String,
    pub href: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SafeRenderedEmail {
    pub blocks: Vec<RenderedBlock>,
    pub plain_preview: String,
    pub stripped_scripts: usize,
    pub blocked_remote_images: Vec<String>,
    pub detected_tracking_pixels: Vec<String>,
}

pub fn render_email_html_safely(html: &str, allow_remote_images: bool) -> SafeRenderedEmail {
    let mut stripped_scripts = 0usize;
    let mut blocked_remote_images = Vec::new();
    let mut detected_tracking_pixels = Vec::new();

    // 1. Strip dangerous active containers completely (<script>, <style>, <iframe>, <object>, <embed>)
    let mut cleaned = html.to_string();
    for tag in ["script", "style", "iframe", "object", "embed"] {
        let (next, count) = strip_tag_block(&cleaned, tag);
        if tag == "script" || tag == "iframe" {
            stripped_scripts += count;
        }
        cleaned = next;
    }

    // 2. Tokenize tags and text into native semantic blocks
    let mut blocks = Vec::new();
    let mut current_kind = RenderedBlockKind::Paragraph;
    let mut current_text = String::new();
    let mut i = 0usize;
    let bytes = cleaned.as_bytes();

    while i < bytes.len() {
        if bytes[i] == b'<' {
            if let Some(rel_end) = cleaned[i..].find('>') {
                let tag_raw = &cleaned[i + 1..i + rel_end];
                let tag_trim = tag_raw.trim();
                let tag_low = tag_trim.to_ascii_lowercase();
                let is_closing = tag_low.starts_with('/');
                let name = tag_low
                    .trim_start_matches('/')
                    .split(|c: char| c.is_whitespace() || c == '/')
                    .next()
                    .unwrap_or("");

                match name {
                    "hr" => {
                        flush_block(&mut blocks, &current_kind, &mut current_text);
                        blocks.push(RenderedBlock {
                            kind: RenderedBlockKind::Divider,
                            text: String::new(),
                            href: None,
                        });
                    }
                    "td" | "th" => {
                        if !is_closing {
                            if name == "th" {
                                current_kind = RenderedBlockKind::TableHeaderRow;
                            } else if current_kind != RenderedBlockKind::TableHeaderRow {
                                current_kind = RenderedBlockKind::TableRow;
                            }
                            if !current_text.is_empty() && !current_text.ends_with('\t') {
                                current_text.push('\t');
                            }
                        }
                    }
                    "h1" | "h2" | "h3" | "p" | "div" | "br" | "li" | "blockquote" | "tr" | "pre" | "code" => {
                        flush_block(&mut blocks, &current_kind, &mut current_text);
                        if !is_closing {
                            current_kind = match name {
                                "h1" | "h2" | "h3" => RenderedBlockKind::Heading,
                                "blockquote" => RenderedBlockKind::Quote,
                                "li" => RenderedBlockKind::ListItem,
                                "pre" | "code" => RenderedBlockKind::CodeBlock,
                                "tr" => RenderedBlockKind::TableRow,
                                _ => RenderedBlockKind::Paragraph,
                            };
                        } else {
                            current_kind = RenderedBlockKind::Paragraph;
                        }
                    }
                    "img" if !is_closing => {
                        if let Some(src) = extract_attr(tag_trim, "src") {
                            let src_low = src.to_ascii_lowercase();
                            let is_remote = src_low.starts_with("http://") || src_low.starts_with("https://");
                            let is_tracker = is_tracking_pixel(tag_trim, &src_low);
                            if is_remote && !allow_remote_images {
                                blocked_remote_images.push(src.clone());
                                if is_tracker {
                                    detected_tracking_pixels.push(src.clone());
                                }
                                flush_block(&mut blocks, &current_kind, &mut current_text);
                                blocks.push(RenderedBlock {
                                    kind: RenderedBlockKind::BlockedImage,
                                    text: if is_tracker {
                                        format!("[Blocked Tracking Pixel: {src}]")
                                    } else {
                                        format!("[Blocked Remote Image: {src}]")
                                    },
                                    href: Some(src),
                                });
                            }
                        }
                    }
                    "a" if !is_closing => {
                        if let Some(raw_href) = extract_attr(tag_trim, "href") {
                            let href: String = raw_href
                                .trim()
                                .chars()
                                .filter(|c| !c.is_control())
                                .collect();
                            let href_low = href.to_ascii_lowercase();
                            if href_low.starts_with("http://")
                                || href_low.starts_with("https://")
                                || href_low.starts_with("mailto:")
                            {
                                flush_block(&mut blocks, &current_kind, &mut current_text);
                                blocks.push(RenderedBlock {
                                    kind: RenderedBlockKind::Link,
                                    text: href.clone(),
                                    href: Some(href),
                                });
                            } else if !href.is_empty() {
                                stripped_scripts += 1;
                            }
                        }
                    }
                    _ => {}
                }
                i += rel_end + 1;
                continue;
            } else {
                let chunk = decode_html_entities(&cleaned[i..]);
                current_text.push_str(&chunk);
                break;
            }
        }
        let next_lt = cleaned[i..].find('<').map(|p| i + p).unwrap_or(bytes.len());
        let chunk = decode_html_entities(&cleaned[i..next_lt]);
        current_text.push_str(&chunk);
        i = next_lt;
    }
    flush_block(&mut blocks, &current_kind, &mut current_text);

    let plain_preview = blocks
        .iter()
        .filter(|b| b.kind != RenderedBlockKind::BlockedImage)
        .map(|b| b.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");

    SafeRenderedEmail {
        blocks,
        plain_preview,
        stripped_scripts,
        blocked_remote_images,
        detected_tracking_pixels,
    }
}

fn flush_block(blocks: &mut Vec<RenderedBlock>, kind: &RenderedBlockKind, text: &mut String) {
    let collapsed = if matches!(kind, RenderedBlockKind::TableHeaderRow | RenderedBlockKind::TableRow) {
        text.split('\t')
            .map(|cell| cell.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|c| !c.is_empty())
            .collect::<Vec<_>>()
            .join("\t")
    } else {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    if !collapsed.is_empty() {
        blocks.push(RenderedBlock {
            kind: kind.clone(),
            text: collapsed,
            href: None,
        });
    }
    text.clear();
}

fn strip_tag_block(input: &str, tag: &str) -> (String, usize) {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    let mut count = 0usize;
    let open_pat = format!("<{tag}");
    let close_pat = format!("</{tag}>");

    while let Some(pos) = rest.to_ascii_lowercase().find(&open_pat) {
        out.push_str(&rest[..pos]);
        let after = &rest[pos..];
        if let Some(close_pos) = after.to_ascii_lowercase().find(&close_pat) {
            rest = &after[close_pos + close_pat.len()..];
            count += 1;
        } else {
            count += 1;
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    (out, count)
}

fn extract_attr(tag: &str, attr: &str) -> Option<String> {
    let low = tag.to_ascii_lowercase();
    let needle = format!("{attr}=");
    let idx = low.find(&needle)?;
    let val_part = tag[idx + needle.len()..].trim_start();
    if let Some(rest) = val_part.strip_prefix('"') {
        rest.find('"').map(|e| rest[..e].to_string())
    } else if let Some(rest) = val_part.strip_prefix('\'') {
        rest.find('\'').map(|e| rest[..e].to_string())
    } else {
        Some(val_part.split_whitespace().next().unwrap_or("").to_string())
    }
}

fn is_tracking_pixel(tag_raw: &str, src_low: &str) -> bool {
    let low = tag_raw.to_ascii_lowercase();
    let is_1x1 = (low.contains("width=\"1\"") || low.contains("width=1"))
        && (low.contains("height=\"1\"") || low.contains("height=1"));
    let tracker_url = src_low.contains("pixel")
        || src_low.contains("track")
        || src_low.contains("/open")
        || src_low.contains("beacon")
        || src_low.contains("utm_");
    is_1x1 || tracker_url
}

fn decode_html_entities(s: &str) -> String {
    s.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_scripts_and_blocks_remote_tracking_pixels_by_default() {
        let html = r#"
            <h1>Invoice Ready</h1>
            <script>alert('xss')</script>
            <p>Your &amp; team invoice is ready.</p>
            <img src="https://track.example.com/pixel.gif?id=42" width="1" height="1" />
            <a href="javascript:steal()">Bad Link</a>
            <a href="https://billing.example.com/inv/9">View Invoice</a>
        "#;
        let rendered = render_email_html_safely(html, false);
        assert_eq!(rendered.stripped_scripts, 2); // <script> + javascript: href
        assert_eq!(rendered.blocked_remote_images.len(), 1);
        assert_eq!(rendered.detected_tracking_pixels.len(), 1);
        assert!(!rendered.plain_preview.contains("alert"));
        assert!(rendered.plain_preview.contains("Invoice Ready"));
        assert!(rendered.plain_preview.contains("Your & team invoice is ready."));
    }

    #[test]
    fn unclosed_angle_bracket_terminates_and_href_allows_only_safe_schemes() {
        let html = "<p>Price &lt; 100 <unclosed_tag_without_end &amp; trailing";
        let rendered = render_email_html_safely(html, false);
        assert!(rendered.plain_preview.contains("Price < 100"));
        assert!(rendered.plain_preview.contains("& trailing"));

        let links_html = r#"
            <a href="  java&#x09;script:alert(1)">obfuscated</a>
            <a href="data:text/html,<script>alert(1)</script>">data</a>
            <a href="  https://safe.example.com/ok ">ok</a>
            <a href="mailto:team@example.com">mail</a>
        "#;
        let rendered_links = render_email_html_safely(links_html, false);
        let hrefs: Vec<&str> = rendered_links
            .blocks
            .iter()
            .filter_map(|b| b.href.as_deref())
            .collect();
        assert_eq!(hrefs, vec!["https://safe.example.com/ok", "mailto:team@example.com"]);
    }
}
