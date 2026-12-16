use anyhow::{Context, Result};
use regex::Regex;
use std::path::Path;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ModEntry {
    pub name: String,
    pub url: Option<String>,
    pub author: Option<String>,
    pub slug: Option<String>,
}

/// Parse a CurseForge-style modlist.html (ul/li/a list).
pub fn parse_modlist_html(path: &Path) -> Result<Vec<ModEntry>> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("reading {}", path.display()))?;
    parse_modlist_html_str(&text)
}

pub fn parse_modlist_html_str(text: &str) -> Result<Vec<ModEntry>> {
    // <li><a href="URL">Name (by Author)</a></li>
    let re = Regex::new(r#"<a\s+href="([^"]+)"[^>]*>([^<]+)</a>"#).unwrap();
    let mut out = Vec::new();
    for cap in re.captures_iter(text) {
        let url = cap.get(1).map(|m| m.as_str().to_string());
        let raw_name = cap.get(2).map(|m| html_unescape(m.as_str().trim())).unwrap_or_default();
        let (name, author) = split_name_author(&raw_name);
        let slug = url.as_deref().and_then(extract_slug);
        out.push(ModEntry { name, url, author, slug });
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(out)
}

fn split_name_author(raw: &str) -> (String, Option<String>) {
    // "Mod Name (by Author)" or "Mod Name (by A, B)"
    if let Some(idx) = raw.rfind("(by ") {
        let name = raw[..idx].trim().to_string();
        let author = raw[idx+4..].trim().trim_end_matches(')').trim().to_string();
        if !name.is_empty() {
            return (name, if author.is_empty() { None } else { Some(author) });
        }
    }
    (raw.to_string(), None)
}

fn extract_slug(url: &str) -> Option<String> {
    // https://www.curseforge.com/minecraft/mc-mods/<slug>
    let parts: Vec<&str> = url.trim_end_matches('/').split('/').collect();
    parts.last().map(|s| s.to_string()).filter(|s| !s.is_empty())
}

fn html_unescape(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parse_basic() {
        let html = r#"<ul><li><a href="https://www.curseforge.com/minecraft/mc-mods/jei">JEI (by mezz)</a></li></ul>"#;
        let v = parse_modlist_html_str(html).unwrap();
        assert_eq!(v[0].name, "JEI");
        assert_eq!(v[0].author.as_deref(), Some("mezz"));
        assert_eq!(v[0].slug.as_deref(), Some("jei"));
    }
}
