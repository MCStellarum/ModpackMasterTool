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
}

impl QuestFile {
    pub fn file_name(&self) -> String {
        self.path.file_name().and_then(|s| s.to_str()).unwrap_or("?").to_string()
    }

    pub fn display_title(&self) -> String {
        match &self.kind {
            QuestFileKind::Chapter => {
                let fname = self.file_name();
                let title = self.root.get_str("title").unwrap_or(&fname);
                if title.starts_with('{') && title.ends_with('}') {
                    format!("{}  {}", fname, title)
                } else {
                    format!("{}  ({})", fname, title)
                }
            }
            QuestFileKind::RewardTable => {
                let fname = self.file_name();
                let title = self.root.get_str("title").unwrap_or("");
                if title.is_empty() { fname } else { format!("{}  ({})", fname, title) }
            }
            _ => self.file_name(),
        }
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
    let mut out = Vec::new();
    let Some(quests) = chapter.get("quests").and_then(|v| v.as_list()) else { return out; };
    for (i, q) in quests.iter().enumerate() {
        let id = q.get_str("id").unwrap_or("").to_string();
        let title = q.get_str("title").unwrap_or("(untitled)").to_string();
        let subtitle = q.get_str("subtitle").unwrap_or("").to_string();
        let icon = quest_display_icon(q);
        let x = q.get_f64("x").unwrap_or(0.0);
        let y = q.get_f64("y").unwrap_or(0.0);
        let shape = q.get_str("shape").unwrap_or("").to_string();
        let dependencies = q.get("dependencies").and_then(|v| v.as_list())
            .map(|l| l.iter().filter_map(|d| d.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default();
        let task_count = q.get("tasks").and_then(|v| v.as_list()).map(|l| l.len()).unwrap_or(0);
        let reward_count = q.get("rewards").and_then(|v| v.as_list()).map(|l| l.len()).unwrap_or(0);
        out.push(QuestSummary { index: i, id, title, subtitle, icon, x, y, shape, dependencies, task_count, reward_count });
    }
    out
}

pub fn quest_icon(v: &SnbtValue) -> String {
    // icon can be a string ("minecraft:stone") or an object ({id:"...", Count:1})
    match v.get("icon") {
        Some(SnbtValue::String(s)) => s.clone(),
        Some(SnbtValue::Compound(_)) => v.get("icon").and_then(|i| i.get_str("id")).unwrap_or("").to_string(),
        _ => String::new(),
    }
}

/// Icon to display: explicit icon, else first task's item id (FTBQuests commonly shows task item).
pub fn quest_display_icon(v: &SnbtValue) -> String {
    let icon = quest_icon(v);
    if !icon.is_empty() {
        return icon;
    }
    // fall back to first item/checkmark task item
    if let Some(tasks) = v.get("tasks").and_then(|x| x.as_list()) {
        for t in tasks {
            if let Some(item) = t.get("item") {
                let id = item_display_id(item);
                if !id.is_empty() { return id; }
            }
        }
    }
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
