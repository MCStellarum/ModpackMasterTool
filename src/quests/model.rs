use crate::util::snbt::SnbtValue;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct QuestFile {
    pub path: PathBuf,
    pub root: SnbtValue,
    pub kind: QuestFileKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuestFileKind {
    Chapter,
    Data,
    ChapterGroups,
    RewardTable,
    Lang,
    Other,
}

impl QuestFile {
    pub fn file_name(&self) -> String {
        self.path.file_name().and_then(|s| s.to_str()).unwrap_or("?").to_string()
    }

    pub fn display_title(&self) -> String {
        // For chapters, prefer filename; title is often a lang key.
        match &self.kind {
            QuestFileKind::Chapter => {
                let fname = self.file_name();
                let title = self.root.get_str("title").unwrap_or(&fname);
                if title.starts_with('{') && title.ends_with('}') {
                    // lang key; show filename plus key hint
                    format!("{}  {}", fname, title)
                } else {
                    format!("{}  ({})", fname, title)
                }
            }
            _ => self.file_name(),
        }
    }

    pub fn quest_count(&self) -> usize {
        self.root.get("quests").and_then(|v| v.as_list()).map(|l| l.len()).unwrap_or(0)
    }
}

#[derive(Debug, Clone)]
pub struct QuestSummary {
    pub index: usize,
    pub id: String,
    pub title: String,
    pub icon: String,
    pub x: f64,
    pub y: f64,
    pub dependencies: Vec<String>,
}

pub fn summarize_quests(chapter: &SnbtValue) -> Vec<QuestSummary> {
    let mut out = Vec::new();
    let Some(quests) = chapter.get("quests").and_then(|v| v.as_list()) else { return out; };
    for (i, q) in quests.iter().enumerate() {
        let id = q.get_str("id").unwrap_or("").to_string();
        let title = q.get_str("title").unwrap_or("(untitled)").to_string();
        let icon = q.get_str("icon").unwrap_or("").to_string();
        let x = q.get_f64("x").unwrap_or(0.0);
        let y = q.get_f64("y").unwrap_or(0.0);
        let dependencies = q.get("dependencies").and_then(|v| v.as_list())
            .map(|l| l.iter().filter_map(|d| d.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default();
        out.push(QuestSummary { index: i, id, title, icon, x, y, dependencies });
    }
    out
}
