use crate::util::snbt::SnbtValue;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuestFileKind {
    Chapter,
    Data,
    ChapterGroups,
    RewardTable,
    Lang,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileFormat {
    Snbt,
    Json,
    Json5,
}

impl FileFormat {
    pub fn label(&self) -> &'static str {
        match self {
            FileFormat::Snbt => "SNBT",
            FileFormat::Json => "JSON",
            FileFormat::Json5 => "JSON5",
        }
    }
}

#[derive(Debug, Clone)]
pub struct QuestFile {
    pub path: PathBuf,
    pub root: SnbtValue,
    pub kind: QuestFileKind,
    pub format: FileFormat,
    pub lang: std::collections::HashMap<String, String>,
}

impl QuestFile {
    pub fn file_name(&self) -> String {
        self.path.file_name().and_then(|s| s.to_str()).unwrap_or("?").to_string()
    }

    pub fn display_title(&self) -> String {
        // Prefer resolved/human title; fall back to filename.
        self.resolved_title().unwrap_or_else(|| self.file_name())
    }

    pub fn unresolved_name_hint(&self) -> String {
        let mut parts = Vec::new();
        let fname = self.file_name();
        parts.push(format!("File: {}", fname));
        if let Some(raw) = self.root.get_str("title") {
            if !raw.trim().is_empty() { parts.push(format!("Raw title: {}", raw)); }
        }
        if let Some(id) = self.root.get_str("id") {
            if !id.trim().is_empty() { parts.push(format!("ID: {}", id)); }
        }
        parts.join("
")
    }

    pub fn resolved_title(&self) -> Option<String> {
        // 1) explicit title field
        if let Some(t) = self.root.get_str("title") {
            if let Some(resolved) = resolve_lang_key(t, &self.lang) {
                let s = clean_display_text(&resolved);
                if !s.is_empty() { return Some(s); }
            }
            let s = clean_display_text(t);
            if !s.is_empty() && !s.starts_with('{') { return Some(s); }
        }
        // 2) chapter id -> chapter.<id>.title
        if let Some(id) = self.root.get_str("id") {
            let key = format!("chapter.{}.title", id);
            if let Some(v) = self.lang.get(&key) {
                let s = clean_display_text(v);
                if !s.is_empty() { return Some(s); }
            }
        }
        // 3) filename stem -> chapter.<stem>.title (best effort)
        let stem = self.path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        if !stem.is_empty() {
            let key = format!("chapter.{}.title", stem);
            if let Some(v) = self.lang.get(&key) {
                let s = clean_display_text(v);
                if !s.is_empty() { return Some(s); }
            }
        }
        None
    }

    pub fn quest_count(&self) -> usize {
        self.root.get("quests").and_then(|v| v.as_list()).map(|l| l.len()).unwrap_or(0)
    }

    pub fn chapter_title(&self) -> String {
        self.root.get_str("title").unwrap_or(&self.file_name()).to_string()
    }
}

#[derive(Debug, Clone)]
pub struct QuestSummary {
    pub index: usize,
    pub id: String,
    pub title: String,
    pub raw_title: String,
    pub subtitle: String,
    pub icon: String,
    pub x: f64,
    pub y: f64,
    pub shape: String,
    pub dependencies: Vec<String>,
    pub task_count: usize,
    pub reward_count: usize,
}

pub fn summarize_quests(chapter: &SnbtValue) -> Vec<QuestSummary> {
    summarize_quests_with_lang(chapter, &std::collections::HashMap::new())
}

pub fn summarize_quests_with_lang(chapter: &SnbtValue, lang: &std::collections::HashMap<String, String>) -> Vec<QuestSummary> {
    let mut out = Vec::new();
    let Some(quests) = chapter.get("quests").and_then(|v| v.as_list()) else { return out; };
    for (i, q) in quests.iter().enumerate() {
        let id = q.get_str("id").unwrap_or("").to_string();
        let raw_title = q.get_str("title").unwrap_or("").to_string();
        let raw_sub = q.get_str("subtitle").unwrap_or("").to_string();

        let title = resolve_quest_text(&raw_title, &id, "title", lang)
            .or_else(|| {
                // try common key forms
                let k = format!("quest.{}.title", id);
                lang.get(&k).map(|s| clean_display_text(s))
            })
            .unwrap_or_else(|| {
                if raw_title.is_empty() || raw_title.starts_with('{') {
                    // Prefer a human-readable fallback over showing raw ID as the main label.
                    String::new()
                } else {
                    clean_display_text(&raw_title)
                }
            });

        let subtitle = resolve_quest_text(&raw_sub, &id, "subtitle", lang)
            .unwrap_or_else(|| clean_display_text(&raw_sub));

        let icon = quest_display_icon(q);
        let x = q.get_f64("x").unwrap_or(0.0);
        let y = q.get_f64("y").unwrap_or(0.0);
        let shape = q.get_str("shape").unwrap_or("").to_string();
        let dependencies = q.get("dependencies").and_then(|v| v.as_list())
            .map(|l| l.iter().filter_map(|d| d.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default();
        let task_count = q.get("tasks").and_then(|v| v.as_list()).map(|l| l.len()).unwrap_or(0);
        let reward_count = q.get("rewards").and_then(|v| v.as_list()).map(|l| l.len()).unwrap_or(0);
        out.push(QuestSummary { index: i, id, title, raw_title, subtitle, icon, x, y, shape, dependencies, task_count, reward_count });
    }
    out
}

fn resolve_quest_text(raw: &str, quest_id: &str, field: &str, lang: &std::collections::HashMap<String, String>) -> Option<String> {
    let raw = raw.trim();
    if !raw.is_empty() {
        if let Some(v) = resolve_lang_key(raw, lang) {
            let s = clean_display_text(&v);
            if !s.is_empty() { return Some(s); }
        }
        if !raw.starts_with('{') {
            return Some(clean_display_text(raw));
        }
    }
    if !quest_id.is_empty() {
        for key in [
            format!("quest.{}.{}", quest_id, field),
            format!("{}.{}", quest_id, field),
        ] {
            if let Some(v) = lang.get(&key) {
                let s = clean_display_text(v);
                if !s.is_empty() { return Some(s); }
            }
        }
    }
    None
}

fn resolve_lang_key(s: &str, lang: &std::collections::HashMap<String, String>) -> Option<String> {
    let t = s.trim();
    let key = t.strip_prefix('{').and_then(|x| x.strip_suffix('}')).unwrap_or(t);
    if key.is_empty() { return None; }
    lang.get(key).cloned().or_else(|| {
        // also try without quotes noise
        let key2 = key.trim_matches('"');
        if key2 != key { lang.get(key2).cloned() } else { None }
    })
}

fn clean_display_text(s: &str) -> String {
    // Strip simple Minecraft formatting codes like &a, &l, &r etc.
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '&' {
            if let Some(&next) = chars.peek() {
                // formatting code or color code
                if "0123456789abcdefklmnorABCDEFKLMNOR".contains(next) {
                    chars.next();
                    continue;
                }
            }
        }
        out.push(c);
    }
    out.trim().to_string()
}

pub fn quest_title_key(quest_id: &str) -> String {
    format!("quest.{}.title", quest_id)
}

pub fn quest_subtitle_key(quest_id: &str) -> String {
    format!("quest.{}.subtitle", quest_id)
}

pub fn quest_desc_key(quest_id: &str) -> String {
    format!("quest.{}.quest_desc", quest_id)
}

pub fn chapter_title_key(chapter_id: &str) -> String {
    format!("chapter.{}.title", chapter_id)
}

pub fn quest_icon(v: &SnbtValue) -> String {
    // icon can be a string ("minecraft:stone") or an object ({id:"...", Count:1, components:{...}})
    match v.get("icon") {
        Some(SnbtValue::String(s)) => s.clone(),
        Some(icon_val @ SnbtValue::Compound(_)) => {
            // FTBQuests custom icon component: {id:"ftbquests:custom_icon", components:{"ftbquests:icon":"ae2:block/controller_lights"}}
            if let Some(comp) = icon_val.get("components").and_then(|c| c.as_compound()) {
                for (k, vv) in comp {
                    if k == "ftbquests:icon" || k == "icon" {
                        if let Some(s) = vv.as_str() {
                            let s = s.trim();
                            if !s.is_empty() { return s.to_string(); }
                        }
                    }
                }
            }
            icon_val.get_str("id").unwrap_or("").to_string()
        }
        _ => String::new(),
    }
}

/// Icon to display: explicit icon, else first task's item id (FTBQuests commonly shows task item).
pub fn quest_display_icon(v: &SnbtValue) -> String {
    let icon = quest_icon(v);
    if !icon.is_empty() {
        // skip unresolved placeholder ids
        if icon == "ftbquests:missing_item" {
            // fall through to task item
        } else {
            return icon;
        }
    }
    // fall back to first item task
    if let Some(tasks) = v.get("tasks").and_then(|x| x.as_list()) {
        for t in tasks {
            if let Some(item) = t.get("item") {
                let id = item_display_id(item);
                if !id.is_empty() { return id; }
            }
        }
    }
    if icon == "ftbquests:missing_item" { return String::new(); }
    String::new()
}

pub fn item_display(v: &SnbtValue) -> String {
    match v {
        SnbtValue::String(s) => s.clone(),
        SnbtValue::Compound(_) => {
            let id = v.get_str("id").unwrap_or("?");
            let count = v.get_i64("Count").or_else(|| v.get_i64("count")).unwrap_or(1);
            if count > 1 { format!("{} x{}", id, count) } else { id.to_string() }
        }
        _ => "?".to_string(),
    }
}

pub fn item_display_id(v: &SnbtValue) -> String {
    match v {
        SnbtValue::String(s) => s.clone(),
        SnbtValue::Compound(_) => v.get_str("id").or_else(|| v.get_str("item")).unwrap_or("").to_string(),
        _ => String::new(),
    }
}

pub fn task_summary(task: &SnbtValue) -> String {
    let t = task.get_str("type").unwrap_or("?");
    match t {
        "item" => {
            let item = task.get("item").map(item_display).unwrap_or_else(|| "?".to_string());
            let count = task.get_i64("count").unwrap_or(1);
            if count > 1 { format!("item: {} x{}", item, count) } else { format!("item: {}", item) }
        }
        "checkmark" => "checkmark".to_string(),
        "kill" => {
            let entity = task.get_str("entity").unwrap_or("?");
            let value = task.get_i64("value").unwrap_or(1);
            format!("kill: {} x{}", entity, value)
        }
        "advancement" => {
            let adv = task.get_str("advancement").unwrap_or("?");
            format!("advancement: {}", adv)
        }
        "xp" => {
            let xp = task.get_i64("value").or_else(|| task.get_i64("xp")).unwrap_or(0);
            format!("xp: {}", xp)
        }
        "dimension" => format!("dimension: {}", task.get_str("dimension").unwrap_or("?")),
        "location" => "location".to_string(),
        "observation" => format!("observation: {}", task.get_str("observe_type").unwrap_or("")),
        other => other.to_string(),
    }
}

pub fn reward_summary(reward: &SnbtValue) -> String {
    let t = reward.get_str("type").unwrap_or("?");
    match t {
        "item" => {
            let item = reward.get("item").map(item_display).unwrap_or_else(|| "?".to_string());
            let count = reward.get_i64("count").unwrap_or(1);
            if count > 1 { format!("item: {} x{}", item, count) } else { format!("item: {}", item) }
        }
        "xp" => format!("xp: {}", reward.get_i64("xp").unwrap_or(0)),
        "xp_levels" => format!("xp levels: {}", reward.get_i64("xp_levels").unwrap_or(0)),
        "command" => {
            let cmd = reward.get_str("command").unwrap_or("");
            let short = if cmd.len() > 50 { format!("{}...", &cmd[..50]) } else { cmd.to_string() };
            format!("command: {}", short)
        }
        "loot" => format!("loot: {}", reward.get_str("table_id").or_else(|| reward.get_str("loot_table")).unwrap_or("?")),
        "random" | "choice" => format!("{}: {}", t, reward.get_str("table_id").unwrap_or("table")),
        other => other.to_string(),
    }
}

pub fn lang_key_text(key: &str) -> Option<&str> {
    // "{ftbquests.chapter.foo.quest123.title}" -> inner key
    let k = key.strip_prefix('{')?.strip_suffix('}')?;
    Some(k)
}
