use anyhow::{Context, Result};
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

fn url_encode_query(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn load_icon_rgba(bytes: &[u8]) -> egui::ColorImage {
    let img = image::load_from_memory(bytes).unwrap_or_else(|_| image::DynamicImage::ImageRgba8(image::RgbaImage::new(1, 1))).to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let pixels = img.into_raw();
    egui::ColorImage::from_rgba_unmultiplied(size, &pixels)
}

fn ui_instance_icon(ui: &mut egui::Ui, icon_path: Option<&str>, size: f32) {
    let rect_size = egui::vec2(size, size);
    if let Some(path) = icon_path {
        let p = PathBuf::from(path);
        if p.is_file() {
            if let Ok(bytes) = std::fs::read(&p) {
                let key = format!("inst_icon:{}", path);
                let tex = ui.ctx().load_texture(key, load_icon_rgba(&bytes), egui::TextureOptions::LINEAR);
                ui.add(egui::Image::new(&tex).fit_to_exact_size(rect_size).corner_radius(4.0));
                return;
            }
        }
    }
    let (rect, _) = ui.allocate_exact_size(rect_size, egui::Sense::hover());
    ui.painter().rect_filled(rect, 4.0, egui::Color32::from_rgb(55, 60, 72));
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "📦", egui::FontId::proportional(size * 0.55), egui::Color32::from_rgb(210, 215, 225));
}

fn open_file_location(path: &Path) {
    if path.as_os_str().is_empty() {
        return;
    }
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("explorer")
            .arg(format!("/select,{}", path.display()))
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg("-R").arg(path).spawn();
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let target = if path.is_dir() {
            path.to_path_buf()
        } else {
            path.parent().unwrap_or(path).to_path_buf()
        };
        let _ = open::that(target);
    }
}

use crate::instances::{self, AppState, InstanceLibrary, SavedInstance};
use crate::kubejs::model::{KubeJsProject, ScriptKind};
use crate::kubejs::scan::scan_kubejs;
use crate::modpack::jar::{scan_mods_dir, JarModInfo};
use crate::modpack::modlist::{parse_modlist_html, ModEntry};
use crate::modpack::index::{ModIndex, ModSort};
use crate::modpack::db::ModCacheDb;
use crate::modpack::Modpack;
use crate::quests::loader::{load_quests_dir, save_quest_file};
use crate::quests::model::{self, summarize_quests, QuestFile, QuestFileKind};
use crate::util::snbt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Tab {
    Dashboard,
    KubeJs,
    Configs,
    Quests,
    Mods,
    Items,
    PackTools,
    Database,
    CrashLogs,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ThemeMode {
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QuestEditMode {
    Visual,
    Code,
}

fn shoot_expansion(tok: &str) -> Option<&'static str> {
    match tok {
        "^recipes" | "^recipe" | "^server" => Some("ServerEvents.recipes(event => {\n  \n})"),
        "^shaped" => Some("event.shaped('minecraft:output', [\n  ' A ',\n  ' B ',\n  ' A '\n], {\n  A: 'minecraft:stone',\n  B: 'minecraft:stick'\n})"),
        "^shapeless" => Some("event.shapeless('minecraft:output', ['minecraft:stone', 'minecraft:stick'])"),
        "^smelting" => Some("event.smelting('minecraft:output', 'minecraft:input')"),
        "^blasting" => Some("event.blasting('minecraft:output', 'minecraft:input')"),
        "^smoking" => Some("event.smoking('minecraft:output', 'minecraft:input')"),
        "^campfire" => Some("event.campfireCooking('minecraft:output', 'minecraft:input')"),
        "^stonecutting" => Some("event.stonecutting('minecraft:output', 'minecraft:input')"),
        "^smithing" => Some("event.smithing('minecraft:netherite_pickaxe', 'minecraft:netherite_upgrade_smithing_template', 'minecraft:diamond_pickaxe', 'minecraft:netherite_ingot')"),
        "^remove" => Some("event.remove({ output: 'modid:item' })"),
        "^removeid" => Some("event.remove({ id: 'modid:recipe_id' })"),
        "^removeinput" => Some("event.remove({ input: 'modid:item' })"),
        "^removemod" => Some("event.remove({ mod: 'modid' })"),
        "^replaceinput" => Some("event.replaceInput({ input: 'modid:old' }, 'modid:old', 'modid:new')"),
        "^replaceoutput" => Some("event.replaceOutput({ output: 'modid:old' }, 'modid:old', 'modid:new')"),
        "^tags" => Some("ServerEvents.tags('item', event => {\n  event.add('forge:ingots/example', 'modid:item')\n})"),
        "^tagblock" => Some("ServerEvents.tags('block', event => {\n  event.add('minecraft:mineable/pickaxe', 'modid:block')\n})"),
        "^tagfluid" => Some("ServerEvents.tags('fluid', event => {\n  event.add('forge:example', 'modid:fluid')\n})"),
        "^loot" => Some("LootJS.modifiers(event => {\n  event.addBlockLootModifier('minecraft:grass').addLoot('minecraft:wheat_seeds')\n})"),
        "^custom" => Some("event.custom({\n  type: 'modid:recipe_type',\n  \n})"),
        "^event.server" | "^event.recipes" => Some("ServerEvents.recipes(event => {\n  \n})"),
        "^event.startup" => Some("StartupEvents.registry('item', event => {\n  // event.create('example_item').displayName('Example Item')\n})"),
        "^event.startup.block" => Some("StartupEvents.registry('block', event => {\n  // event.create('example_block').displayName('Example Block')\n})"),
        "^event.startup.fluid" => Some("StartupEvents.registry('fluid', event => {\n  // event.create('example_fluid').displayName('Example Fluid')\n})"),
        "^event.client" => Some("ClientEvents.loggedIn(event => {\n  \n})"),
        "^event.tags" => Some("ServerEvents.tags('item', event => {\n  \n})"),
        "^event.blockloot" => Some("ServerEvents.blockLootTables(event => {\n  \n})"),
        "^datapack" | "^jsonrecipe" => Some("{\n  \"type\": \"minecraft:crafting_shapeless\",\n  \"ingredients\": [\n    { \"item\": \"minecraft:stone\" }\n  ],\n  \"result\": { \"item\": \"minecraft:cobblestone\", \"count\": 1 }\n}"),
        "^lootjson" => Some("{\n  \"type\": \"minecraft:block\",\n  \"pools\": [\n    {\n      \"rolls\": 1,\n      \"entries\": [\n        { \"type\": \"minecraft:item\", \"name\": \"minecraft:stone\" }\n      ]\n    }\n  ]\n}"),
        _ => None,
    }
}

#[derive(Debug, Clone)]
struct KubeDiag {
    line: usize,
    level: &'static str,
    message: String,
}

fn comment_prefix_for_path(path: Option<&Path>) -> &'static str {
    let ext = path.and_then(|p| p.extension()).and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
    match ext.as_str() {
        "js" | "ts" | "mjs" | "cjs" | "jsx" | "tsx" | "java" | "json5" => "//",
        "toml" | "yaml" | "yml" | "sh" | "bash" | "zsh" | "properties" | "cfg" | "conf" | "ini" | "txt" => "#",
        "json" | "mcmeta" => "//", // json has no comments, but best-effort for local editing
        _ => "//",
    }
}

fn char_to_byte_idx(s: &str, char_idx: usize) -> usize {
    s.char_indices().nth(char_idx).map(|(i, _)| i).unwrap_or(s.len())
}

fn toggle_line_comments(text: &str, sel_start_char: usize, sel_end_char: usize, prefix: &str) -> (String, usize, usize) {
    let start_b = char_to_byte_idx(text, sel_start_char.min(text.chars().count()));
    let end_b = char_to_byte_idx(text, sel_end_char.min(text.chars().count()));
    let (start_b, end_b) = if start_b <= end_b { (start_b, end_b) } else { (end_b, start_b) };

    // expand to full lines
    let line_start = text[..start_b].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let mut line_end = text[end_b..].find('\n').map(|i| end_b + i).unwrap_or(text.len());
    // if selection ends exactly at line start (and not empty), don't include next line
    if sel_start_char != sel_end_char && end_b == line_start && line_start > 0 {
        line_end = line_start.saturating_sub(1);
    }
    let block = &text[line_start..line_end];
    let lines: Vec<&str> = block.split('\n').collect();

    let prefix_sp = format!("{} ", prefix);
    let all_commented = lines.iter().filter(|l| !l.trim().is_empty()).all(|l| l.trim_start().starts_with(prefix));

    let mut out_lines: Vec<String> = Vec::new();
    for l in &lines {
        if l.trim().is_empty() {
            out_lines.push((*l).to_string());
            continue;
        }
        if all_commented {
            // uncomment
            if let Some(pos) = l.find(&prefix_sp) {
                let mut nl = String::new();
                nl.push_str(&l[..pos]);
                nl.push_str(&l[pos + prefix_sp.len()..]);
                out_lines.push(nl);
            } else if let Some(pos) = l.find(prefix) {
                let mut nl = String::new();
                nl.push_str(&l[..pos]);
                nl.push_str(&l[pos + prefix.len()..]);
                out_lines.push(nl);
            } else {
                out_lines.push((*l).to_string());
            }
        } else {
            // comment: insert after leading whitespace
            let indent = l.chars().take_while(|c| c.is_whitespace()).collect::<String>();
            let rest = &l[indent.len()..];
            out_lines.push(format!("{}{} {}", indent, prefix, rest));
        }
    }
    let new_block = out_lines.join("\n");
    let mut new_text = String::new();
    new_text.push_str(&text[..line_start]);
    new_text.push_str(&new_block);
    new_text.push_str(&text[line_end..]);

    // keep selection roughly covering the affected block
    let new_start = line_start;
    let new_end = line_start + new_block.len();
    let new_start_char = text[..new_start].chars().count();
    // recompute against new_text for safety
    let new_end_char = new_text[..new_end.min(new_text.len())].chars().count();
    (new_text, new_start_char, new_end_char)
}

fn indent_lines(text: &str, sel_start_char: usize, sel_end_char: usize, outdent: bool) -> (String, usize, usize) {
    let start_b = char_to_byte_idx(text, sel_start_char.min(text.chars().count()));
    let end_b = char_to_byte_idx(text, sel_end_char.min(text.chars().count()));
    let (start_b, end_b) = if start_b <= end_b { (start_b, end_b) } else { (end_b, start_b) };
    let line_start = text[..start_b].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line_end = text[end_b..].find('\n').map(|i| end_b + i).unwrap_or(text.len());
    let block = &text[line_start..line_end];
    let lines: Vec<&str> = block.split('\n').collect();
    let mut out_lines: Vec<String> = Vec::new();
    for l in &lines {
        if outdent {
            if let Some(rest) = l.strip_prefix("    ") {
                out_lines.push(rest.to_string());
            } else if let Some(rest) = l.strip_prefix('\t') {
                out_lines.push(rest.to_string());
            } else if let Some(rest) = l.strip_prefix("  ") {
                out_lines.push(rest.to_string());
            } else {
                out_lines.push((*l).to_string());
            }
        } else {
            if l.is_empty() { out_lines.push("    ".to_string()); }
            else { out_lines.push(format!("    {}", l)); }
        }
    }
    let new_block = out_lines.join("\n");
    let mut new_text = String::new();
    new_text.push_str(&text[..line_start]);
    new_text.push_str(&new_block);
    new_text.push_str(&text[line_end..]);
    let new_start_char = new_text[..line_start].chars().count();
    let new_end_char = new_text[..(line_start + new_block.len()).min(new_text.len())].chars().count();
    (new_text, new_start_char, new_end_char)
}

fn duplicate_line_or_selection(text: &str, sel_start_char: usize, sel_end_char: usize) -> (String, usize, usize) {
    let (s, e) = if sel_start_char <= sel_end_char { (sel_start_char, sel_end_char) } else { (sel_end_char, sel_start_char) };
    if s != e {
        let sb = char_to_byte_idx(text, s.min(text.chars().count()));
        let eb = char_to_byte_idx(text, e.min(text.chars().count()));
        let selected = text[sb..eb].to_string();
        let mut new_text = String::new();
        new_text.push_str(&text[..eb]);
        new_text.push_str(&selected);
        new_text.push_str(&text[eb..]);
        let ns = e;
        let ne = e + selected.chars().count();
        return (new_text, ns, ne);
    }
    let cur_b = char_to_byte_idx(text, s.min(text.chars().count()));
    let line_start = text[..cur_b].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line_end = text[cur_b..].find('\n').map(|i| cur_b + i).unwrap_or(text.len());
    let line = text[line_start..line_end].to_string();
    let mut new_text = String::new();
    new_text.push_str(&text[..line_end]);
    new_text.push('\n');
    new_text.push_str(&line);
    new_text.push_str(&text[line_end..]);
    let offset = 1 + line.chars().count();
    (new_text, s + offset, s + offset)
}

fn delete_selected_lines(text: &str, sel_start_char: usize, sel_end_char: usize) -> (String, usize, usize) {
    let (s, e) = if sel_start_char <= sel_end_char { (sel_start_char, sel_end_char) } else { (sel_end_char, sel_start_char) };
    let sb = char_to_byte_idx(text, s.min(text.chars().count()));
    let eb = char_to_byte_idx(text, e.min(text.chars().count()));
    let line_start = text[..sb].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let mut line_end = text[eb..].find('\n').map(|i| eb + i + 1).unwrap_or(text.len()); // include trailing newline when possible
    if line_end > text.len() { line_end = text.len(); }
    // if deleting last line without trailing newline, also remove preceding newline
    let mut del_start = line_start;
    let del_end = line_end;
    if del_end == text.len() && del_start > 0 && text.as_bytes().get(del_start - 1) == Some(&b'\n') && !text[line_start..del_end].ends_with('\n') {
        del_start -= 1;
    }
    let mut new_text = String::new();
    new_text.push_str(&text[..del_start]);
    new_text.push_str(&text[del_end..]);
    let new_cursor = new_text[..del_start.min(new_text.len())].chars().count();
    (new_text, new_cursor, new_cursor)
}

fn move_lines(text: &str, sel_start_char: usize, sel_end_char: usize, up: bool) -> (String, usize, usize) {
    let (s, e) = if sel_start_char <= sel_end_char { (sel_start_char, sel_end_char) } else { (sel_end_char, sel_start_char) };
    let sb = char_to_byte_idx(text, s.min(text.chars().count()));
    let eb = char_to_byte_idx(text, e.min(text.chars().count()));
    let line_start = text[..sb].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line_end = text[eb..].find('\n').map(|i| eb + i).unwrap_or(text.len());
    let block = text[line_start..line_end].to_string();
    if up {
        if line_start == 0 { return (text.to_string(), s, e); }
        let prev_start = text[..line_start - 1].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let prev = text[prev_start..line_start - 1].to_string();
        let mut new_text = String::new();
        new_text.push_str(&text[..prev_start]);
        new_text.push_str(&block);
        new_text.push('\n');
        new_text.push_str(&prev);
        new_text.push_str(&text[line_end..]);
        let delta = prev.chars().count() + 1;
        return (new_text, s.saturating_sub(delta), e.saturating_sub(delta));
    } else {
        if line_end >= text.len() { return (text.to_string(), s, e); }
        let next_end = text[line_end + 1..].find('\n').map(|i| line_end + 1 + i).unwrap_or(text.len());
        let next = text[line_end + 1..next_end].to_string();
        let mut new_text = String::new();
        new_text.push_str(&text[..line_start]);
        new_text.push_str(&next);
        new_text.push('\n');
        new_text.push_str(&block);
        new_text.push_str(&text[next_end..]);
        let delta = next.chars().count() + 1;
        return (new_text, s + delta, e + delta);
    }
}

fn select_current_line(text: &str, cursor_char: usize) -> (usize, usize) {
    let cur_b = char_to_byte_idx(text, cursor_char.min(text.chars().count()));
    let line_start = text[..cur_b].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line_end = text[cur_b..].find('\n').map(|i| cur_b + i).unwrap_or(text.len());
    (text[..line_start].chars().count(), text[..line_end].chars().count())
}

fn keybind_pressed(ui: &egui::Ui, spec: &str) -> bool {
    let spec = spec.trim();
    if spec.is_empty() { return false; }
    // Allow alternatives separated by '|', e.g. "Ctrl+Y|Ctrl+Shift+Z"
    for alt_spec in spec.split('|').map(|s| s.trim()).filter(|s| !s.is_empty()) {
        let mut ctrl = false;
        let mut shift = false;
        let mut alt = false;
        let mut key_name: Option<String> = None;
        for part in alt_spec.split('+').map(|s| s.trim()).filter(|s| !s.is_empty()) {
            let p = part.to_ascii_lowercase();
            match p.as_str() {
                "ctrl" | "control" | "cmd" | "command" | "meta" => ctrl = true,
                "shift" => shift = true,
                "alt" | "option" => alt = true,
                _ => key_name = Some(p),
            }
        }
        let Some(key_name) = key_name else { continue; };
        let key = match key_name.as_str() {
            "a" => egui::Key::A, "b" => egui::Key::B, "c" => egui::Key::C, "d" => egui::Key::D, "e" => egui::Key::E,
            "f" => egui::Key::F, "g" => egui::Key::G, "h" => egui::Key::H, "i" => egui::Key::I, "j" => egui::Key::J,
            "k" => egui::Key::K, "l" => egui::Key::L, "m" => egui::Key::M, "n" => egui::Key::N, "o" => egui::Key::O,
            "p" => egui::Key::P, "q" => egui::Key::Q, "r" => egui::Key::R, "s" => egui::Key::S, "t" => egui::Key::T,
            "u" => egui::Key::U, "v" => egui::Key::V, "w" => egui::Key::W, "x" => egui::Key::X, "y" => egui::Key::Y,
            "z" => egui::Key::Z,
            "0" => egui::Key::Num0, "1" => egui::Key::Num1, "2" => egui::Key::Num2, "3" => egui::Key::Num3, "4" => egui::Key::Num4,
            "5" => egui::Key::Num5, "6" => egui::Key::Num6, "7" => egui::Key::Num7, "8" => egui::Key::Num8, "9" => egui::Key::Num9,
            "tab" => egui::Key::Tab,
            "enter" | "return" => egui::Key::Enter,
            "backspace" => egui::Key::Backspace,
            "delete" | "del" => egui::Key::Delete,
            "up" | "arrowup" => egui::Key::ArrowUp,
            "down" | "arrowdown" => egui::Key::ArrowDown,
            "left" | "arrowleft" => egui::Key::ArrowLeft,
            "right" | "arrowright" => egui::Key::ArrowRight,
            "home" => egui::Key::Home,
            "end" => egui::Key::End,
            "pageup" => egui::Key::PageUp,
            "pagedown" => egui::Key::PageDown,
            "space" => egui::Key::Space,
            "/" | "slash" => egui::Key::Slash,
            "[" | "openbracket" => egui::Key::OpenBracket,
            "]" | "closebracket" => egui::Key::CloseBracket,
            "\\" | "backslash" => egui::Key::Backslash,
            "-" | "minus" => egui::Key::Minus,
            "=" | "equals" => egui::Key::Equals,
            _ => continue,
        };
        let pressed = ui.input(|i| i.modifiers.command == ctrl && i.modifiers.shift == shift && i.modifiers.alt == alt && i.key_pressed(key));
        if pressed { return true; }
    }
    false
}

fn extract_stage_number(s: &str) -> Option<i32> {
    // matches stage_3, age_7, _3.png etc.
    let lower = s.to_lowercase();
    for key in ["stage_", "age_", "level_"] {
        if let Some(pos) = lower.rfind(key) {
            let tail = &lower[pos + key.len()..];
            let num: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(n) = num.parse::<i32>() { return Some(n); }
        }
    }
    None
}

fn pick_best_item_texture(paths: &[PathBuf], id: &str) -> Option<PathBuf> {
    if paths.is_empty() { return None; }
    let mut best: Option<(i32, usize)> = None; // (score, idx)
    for (i, p) in paths.iter().enumerate() {
        let s = p.to_string_lossy().to_lowercase();
        let name = p.file_name().and_then(|x| x.to_str()).unwrap_or("").to_lowercase();
        let mut score = 0i32;
        if let Some(stage) = extract_stage_number(&s).or_else(|| extract_stage_number(&name)) {
            score += 200 + stage.min(100); // prefer final stage
        }
        // front face preference
        if name.contains("front") || s.contains("/front") { score += 50; }
        if name.contains("side") || name.contains("_side") { score -= 15; }
        if name.contains("top") || name.contains("_top") { score -= 15; }
        if name.contains("bottom") || name.contains("_bottom") { score -= 15; }
        if name.contains("back") || name.contains("_back") { score -= 10; }
        if name.contains("particle") { score -= 30; }
        if name.contains("overlay") { score -= 20; }
        if name.contains("inventory") { score += 10; }
        // prefer item texture over generic block texture if ambiguous
        if s.contains("/textures/item/") || s.contains("/textures/items/") { score += 5; }
        if s.contains("/textures/block/") || s.contains("/textures/blocks/") { score += 3; }
        // avoid animated/mcmeta companion weirdness not applicable here (png only)
        if best.as_ref().map(|(bs, _)| score > *bs).unwrap_or(true) {
            best = Some((score, i));
        }
    }
    best.map(|(_, i)| paths[i].clone())
}

fn draw_missing_mc_texture(painter: &egui::Painter, rect: egui::Rect) {
    let magenta = egui::Color32::from_rgb(248, 0, 248);
    let black = egui::Color32::from_rgb(0, 0, 0);
    let cols = 2;
    let rows = 2;
    let w = rect.width() / cols as f32;
    let h = rect.height() / rows as f32;
    for y in 0..rows {
        for x in 0..cols {
            let r = egui::Rect::from_min_size(
                egui::pos2(rect.left() + x as f32 * w, rect.top() + y as f32 * h),
                egui::vec2(w, h),
            );
            let c = if (x + y) % 2 == 0 { magenta } else { black };
            painter.rect_filled(r, 0.0, c);
        }
    }
    painter.rect_stroke(rect, 0.0, egui::Stroke::new(1.0, egui::Color32::from_rgb(40, 40, 40)), egui::StrokeKind::Inside);
}

fn stage_base_id(id: &str) -> (String, Option<i32>) {
    let lower = id.to_lowercase();
    for key in ["_stage_", "_age_", "_level_"] {
        if let Some(pos) = lower.rfind(key) {
            let (base, rest) = lower.split_at(pos);
            let num_part = &rest[key.len()..];
            let num: String = num_part.chars().take_while(|c| c.is_ascii_digit()).collect();
            if !num.is_empty() {
                if let Ok(n) = num.parse::<i32>() {
                    // preserve original namespace/path casing? use lower base for grouping
                    return (base.to_string(), Some(n));
                }
            }
        }
    }
    (lower, None)
}

fn analyze_kube_script(text: &str) -> Vec<KubeDiag> {
    let mut diags = Vec::new();
    let mut stack: Vec<(char, usize)> = Vec::new();
    let mut in_str: Option<char> = None;
    let mut escape = false;
    let mut line = 1usize;
    for ch in text.chars() {
        if ch == '\n' { line += 1; }
        if let Some(q) = in_str {
            if escape { escape = false; continue; }
            if ch == '\\' { escape = true; continue; }
            if ch == q { in_str = None; }
            continue;
        }
        match ch {
            '\'' | '"' | '`' => in_str = Some(ch),
            '(' | '{' | '[' => stack.push((ch, line)),
            ')' => match stack.pop() {
                Some(('(', _)) => {}
                Some((other, l)) => diags.push(KubeDiag { line, level: "error", message: format!("Mismatched ')' (opened '{}' on line {})", other, l) }),
                None => diags.push(KubeDiag { line, level: "error", message: "Unexpected ')'".into() }),
            },
            '}' => match stack.pop() {
                Some(('{', _)) => {}
                Some((other, l)) => diags.push(KubeDiag { line, level: "error", message: format!("Mismatched '}}' (opened '{}' on line {})", other, l) }),
                None => diags.push(KubeDiag { line, level: "error", message: "Unexpected '}'".into() }),
            },
            ']' => match stack.pop() {
                Some(('[', _)) => {}
                Some((other, l)) => diags.push(KubeDiag { line, level: "error", message: format!("Mismatched ']' (opened '{}' on line {})", other, l) }),
                None => diags.push(KubeDiag { line, level: "error", message: "Unexpected ']'".into() }),
            },
            _ => {}
        }
    }
    if let Some(q) = in_str {
        diags.push(KubeDiag { line, level: "error", message: format!("Unclosed string ({})", q) });
    }
    for (ch, l) in stack {
        diags.push(KubeDiag { line: l, level: "error", message: format!("Unclosed '{}'", ch) });
    }
    let lower = text.to_lowercase();
    let has_event_wrapper = lower.contains("serverevents.")
        || lower.contains("clientevents.")
        || lower.contains("startupjs")
        || lower.contains("startup_events")
        || lower.contains("itemevents.")
        || lower.contains("blockevents.")
        || lower.contains("levelevents.")
        || lower.contains("worldevents.")
        || lower.contains("networkevents.")
        || lower.contains("entityevents.");
    if !has_event_wrapper {
        if lower.contains("event.shaped") || lower.contains("event.shapeless") || lower.contains("event.smelting") {
            diags.push(KubeDiag { line: 1, level: "warn", message: "Recipe calls found but no ServerEvents.recipes(...) wrapper detected".into() });
        }
    }
    if diags.is_empty() {
        diags.push(KubeDiag { line: 0, level: "ok", message: "No basic syntax issues found.".into() });
    }
    diags
}

#[derive(Debug, Clone)]
struct KubeSnapshot {
    script_text: String,
    script_dirty: bool,
    label: String,
    ts: std::time::SystemTime,
}

#[derive(Debug, Clone)]
struct ActionLogEntry {
    ts: std::time::SystemTime,
    message: String,
}

fn format_log_time(ts: std::time::SystemTime) -> String {
    let dur = ts.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let secs = dur.as_secs() as i64;
    let s = secs % 86400;
    let h = (s / 3600) as u32;
    let m = ((s % 3600) / 60) as u32;
    let sec = (s % 60) as u32;
    format!("{:02}:{:02}:{:02} UTC", h, m, sec)
}

fn kubejs_syntax_layouter(ui: &egui::Ui, text: &str, _wrap_width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    let font = egui::TextFormat::simple(egui::FontId::monospace(13.0), ui.visuals().text_color());
    let comment = egui::TextFormat::simple(egui::FontId::monospace(13.0), egui::Color32::from_rgb(120, 170, 120));
    let stringc = egui::TextFormat::simple(egui::FontId::monospace(13.0), egui::Color32::from_rgb(220, 190, 120));
    let keyw = egui::TextFormat::simple(egui::FontId::monospace(13.0), egui::Color32::from_rgb(120, 180, 255));
    let numc = egui::TextFormat::simple(egui::FontId::monospace(13.0), egui::Color32::from_rgb(200, 160, 255));
    let callc = egui::TextFormat::simple(egui::FontId::monospace(13.0), egui::Color32::from_rgb(255, 220, 140));

    let keywords = ["function","const","let","var","return","if","else","for","while","true","false","null","undefined","new","this"];
    let mut i = 0usize;
    let bytes = text.as_bytes();
    while i < bytes.len() {
        // comment //
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i+1] == b'/' {
            let start = i;
            while i < bytes.len() && bytes[i] != b'\n' { i += 1; }
            job.append(&text[start..i], 0.0, comment.clone());
            continue;
        }
        // strings
        if bytes[i] == b'\'' || bytes[i] == b'"' || bytes[i] == b'`' {
            let quote = bytes[i] as char;
            let start = i;
            i += 1;
            let mut esc = false;
            while i < bytes.len() {
                let ch = text[i..].chars().next().unwrap_or('\0');
                let ch_len = ch.len_utf8();
                if esc { esc = false; i += ch_len; continue; }
                if ch == '\\' { esc = true; i += ch_len; continue; }
                i += ch_len;
                if ch == quote { break; }
                if quote != '`' && ch == '\n' { break; }
            }
            job.append(&text[start..i], 0.0, stringc.clone());
            continue;
        }
        // number
        let ch = text[i..].chars().next().unwrap_or('\0');
        if ch.is_ascii_digit() {
            let start = i;
            i += ch.len_utf8();
            while i < bytes.len() {
                let c = text[i..].chars().next().unwrap_or('\0');
                if c.is_ascii_alphanumeric() || c == '.' || c == '_' { i += c.len_utf8(); } else { break; }
            }
            job.append(&text[start..i], 0.0, numc.clone());
            continue;
        }
        // identifier / keyword
        if ch.is_alphabetic() || ch == '_' || ch == '$' {
            let start = i;
            i += ch.len_utf8();
            while i < bytes.len() {
                let c = text[i..].chars().next().unwrap_or('\0');
                if c.is_alphanumeric() || c == '_' || c == '$' { i += c.len_utf8(); } else { break; }
            }
            let token = &text[start..i];
            let mut j = i;
            while j < bytes.len() && bytes[j] == b' ' { j += 1; }
            let is_call = j < bytes.len() && bytes[j] == b'(';
            if keywords.contains(&token) {
                job.append(token, 0.0, keyw.clone());
            } else if is_call || token.starts_with("ServerEvents") || token.starts_with("StartupEvents") || token.starts_with("ClientEvents") {
                job.append(token, 0.0, callc.clone());
            } else {
                job.append(token, 0.0, font.clone());
            }
            continue;
        }
        // other
        let len = ch.len_utf8();
        job.append(&text[i..i+len], 0.0, font.clone());
        i += len;
    }
    ui.fonts(|f| f.layout_job(job))
}

fn log_syntax_layouter(ui: &egui::Ui, text: &str, _wrap_width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    let normal = egui::TextFormat::simple(egui::FontId::monospace(12.5), ui.visuals().text_color());
    let dim = egui::TextFormat::simple(egui::FontId::monospace(12.5), egui::Color32::from_rgb(140, 150, 165));
    let err = egui::TextFormat::simple(egui::FontId::monospace(12.5), egui::Color32::from_rgb(255, 120, 120));
    let warn = egui::TextFormat::simple(egui::FontId::monospace(12.5), egui::Color32::from_rgb(255, 210, 120));
    let info = egui::TextFormat::simple(egui::FontId::monospace(12.5), egui::Color32::from_rgb(120, 200, 255));
    let ok = egui::TextFormat::simple(egui::FontId::monospace(12.5), egui::Color32::from_rgb(140, 220, 140));
    let ts = egui::TextFormat::simple(egui::FontId::monospace(12.5), egui::Color32::from_rgb(180, 160, 255));
    let pathc = egui::TextFormat::simple(egui::FontId::monospace(12.5), egui::Color32::from_rgb(255, 220, 140));

    for (i, line) in text.split_inclusive('\n').enumerate() {
        let l = line.trim_end_matches('\n');
        let lower = l.to_lowercase();
        let fmt = if lower.contains("error") || lower.contains("exception") || lower.contains("fatal") || lower.contains("panic") || lower.contains("caused by:") {
            err.clone()
        } else if lower.contains("warn") {
            warn.clone()
        } else if lower.contains("info]") || lower.contains("[info") || lower.contains("debug]") {
            info.clone()
        } else if lower.contains("success") || lower.contains("loaded") {
            ok.clone()
        } else if l.starts_with("	at ") || l.starts_with("\tat ") || l.starts_with("    at ") {
            dim.clone()
        } else {
            normal.clone()
        };

        // simple timestamp/path highlighting by splitting chunks
        let mut rest = l;
        let mut emitted = false;
        // timestamp like 12:34:56 or [12:34:56]
        if rest.len() >= 8 {
            let bytes = rest.as_bytes();
            let looks_ts = (bytes.get(0).map(|c| c.is_ascii_digit()).unwrap_or(false)
                && bytes.get(2) == Some(&b':') && bytes.get(5) == Some(&b':'))
                || (bytes.get(0) == Some(&b'[') && bytes.get(3) == Some(&b':'));
            if looks_ts {
                let end = rest.find(' ').unwrap_or(rest.len().min(12));
                job.append(&rest[..end], 0.0, ts.clone());
                rest = &rest[end..];
                emitted = true;
            }
        }
        if !rest.is_empty() {
            // highlight path-like tokens roughly
            if rest.contains('/') || rest.contains(".java:") || rest.contains(".js:") || rest.contains(".rs:") {
                // emit as fmt but keep (good enough without heavy parsing)
                job.append(rest, 0.0, if emitted { fmt.clone() } else { fmt.clone() });
            } else {
                job.append(rest, 0.0, if emitted { fmt.clone() } else { fmt.clone() });
            }
        }
        if line.ends_with('\n') {
            job.append("\n", 0.0, normal.clone());
        }
        let _ = i;
    }
    if text.is_empty() { job.append("", 0.0, normal); }
    ui.fonts(|f| f.layout_job(job))
}

pub struct PackBenchApp {
    tab: Tab,
    theme: ThemeMode,
    modpack_path_input: String,
    modpack: Option<Modpack>,
    status: String,

    // Instances
    instance_library: InstanceLibrary,
    scanned_instances: Vec<SavedInstance>,
    new_folder_input: String,

    // KubeJS
    kube_project: Option<KubeJsProject>,
    selected_script: Option<usize>,
    script_text: String,
    script_dirty: bool,
    open_script_tabs: Vec<OpenScriptTab>,
    script_filter: String,
    script_kind_filter: Option<ScriptKind>,
    new_script_name: String,
    new_script_kind: ScriptKind,
    kube_undo: Vec<KubeSnapshot>,
    kube_redo: Vec<KubeSnapshot>,
    kube_action_log: Vec<ActionLogEntry>,
    kube_history_limit: usize,
    kube_log_retention_minutes: u64,
    kube_last_edit_at: Option<std::time::Instant>,
    kube_last_snapshot_text: String,
    kube_show_shoots: bool,
    kube_shoot_filter: String,
    kube_show_find_replace: bool,
    kube_find_query: String,
    kube_replace_query: String,
    kube_last_find_idx: Option<usize>,
    kube_auto_indent: bool,
    kube_max_open_tabs: usize,
    kube_zebra_stripes: bool,
    ui: UiVisibility,

    // Quests
    quest_files: Vec<QuestFile>,
    selected_quest_file: Option<usize>,
    selected_quest: Option<usize>,
    quest_filter: String,
    quest_editor_raw: String,
    quest_editor_dirty: bool,
    quest_message: String,
    quest_edit_mode: QuestEditMode,
    show_code_editor: bool,
    show_quest_map: bool,
    selected_task: Option<usize>,
    selected_reward: Option<usize>,
    selected_reward_table_entry: Option<usize>,
    allow_lang_key_overwrite: bool,

    // Mods
    mod_entries: Vec<ModEntry>,
    jar_mods: Vec<JarModInfo>,
    mod_filter: String,
    show_jars: bool,

    // Item/mod index
    mod_index: ModIndex,
    mod_sort: ModSort,
    mod_sort_desc: bool,
    mod_detail_id: Option<String>,
    mod_detail_filter: String,
    mod_detail_tab: String,
    selected_mod_id: Option<String>,
    selected_mod_namespace: Option<String>,
    item_filter: String,
    group_by_namespace: bool,
    item_grid_scale: f32,
    items_cache_key: String,
    items_cache: Vec<(String, String, String)>,
    selected_item_popup: Option<String>,
    mod_scan_db: Option<ModCacheDb>,
    mod_scan_status: String,
    db_rows: Vec<crate::modpack::db::CachedScanRow>,
    db_stats: crate::modpack::db::DbStats,
    db_filter: String,
    db_status: String,
    crash_logs: Vec<PathBuf>,
    selected_crash_log: Option<usize>,
    crash_log_text: String,
    crash_log_filter: String,
    crash_logs_last_refresh: Option<std::time::Instant>,
    crash_logs_auto_refresh: bool,
    crash_logs_tail: bool,
    probejs_ids: Vec<String>,
    probejs_last_scan: Option<std::time::Instant>,
    probejs_scan_path: Option<std::path::PathBuf>,

    // LSP (optional, external language server)
    lsp_client: Option<crate::lsp::LspClient>,
    lsp_rx: Option<std::sync::mpsc::Receiver<crate::lsp::LspEvent>>,
    lsp_status: String,
    lsp_command: String,
    lsp_enabled: bool,
    lsp_doc_version: i32,
    lsp_open_uri: Option<String>,
    lsp_open_path: Option<PathBuf>,
    lsp_diagnostics: std::collections::BTreeMap<String, Vec<crate::lsp::LspDiagnostic>>, // uri -> diagnostics
    lsp_last_change_at: Option<std::time::Instant>,
    lsp_last_sent_change_at: Option<std::time::Instant>,

    // Quest art assets
    quest_asset_filter: String,
    app_state: AppState,
    icon_texture_cache: std::collections::HashMap<String, Option<PathBuf>>,
    icon_jobs_queued: std::collections::HashSet<String>,
    icon_rx: Option<std::sync::mpsc::Receiver<(String, Option<PathBuf>)>>,
    icon_loading_total: usize,
    icon_loading_done: usize,
    is_loading_modpack: bool,
    selected_quest_image: Option<usize>,
    sidebar_hover_active: bool,
    sidebar_anim: f32,

    // Pack tools (FancyMenu / Discord RPC / BisectHosting)
    pack_tool_status: String,
    sdrp_path: String,
    sdrp_text: String,
    sdrp_dirty: bool,
    bhmenu_path: String,
    bhmenu_partner_id: String,
    bhmenu_pack_id: String,
    bhmenu_raw_text: String,
    bhmenu_dirty: bool,
    fancymenu_files: Vec<PathBuf>,
    selected_fancymenu_file: Option<usize>,
    fancymenu_file_text: String,
    fancymenu_file_dirty: bool,

    // Configs
    config_project: ConfigProject,
    selected_config: Option<usize>,
    config_text: String,
    config_dirty: bool,
    config_filter: String,
    config_source_filter: ConfigSourceFilter,

    // Tree context menus
    config_tree_menu: FsTreeMenuState,
    kube_tree_menu: FsTreeMenuState,
    config_tree_bulk_action: Option<bool>,
    config_tree_branch_action: Option<(String, bool)>,
    kube_tree_bulk_action: Option<bool>,
    kube_tree_branch_action: Option<(String, bool)>,
    pending_delete_path: Option<PathBuf>,
}


#[derive(Debug, Clone)]
struct QuestMapImage {
    index: usize,
    path: String,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    rotation: f64,
    order: i64,
}

use walkdir::WalkDir;

#[derive(Debug, Clone, PartialEq, Eq)]
struct ConfigFileEntry {
    path: PathBuf,
    root: PathBuf, // source root (config dir / defaultconfigs dir / world serverconfig dir)
    rel: String,   // relative to source root
    source: String, // config / defaultconfigs / world-serverconfig
    world: String,  // save/world name for world-serverconfig, else empty
}

#[derive(Debug, Clone, Default)]
struct ConfigProject {
    files: Vec<ConfigFileEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ConfigSourceFilter {
    All,
    Config,
    DefaultConfigs,
    WorldServerConfig,
}

impl ConfigSourceFilter {
    fn label(&self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Config => "config/",
            Self::DefaultConfigs => "defaultconfigs/",
            Self::WorldServerConfig => "world serverconfig",
        }
    }
}
#[derive(Debug, Clone)]
struct OpenScriptTab {
    script_idx: usize,
    text: String,
    dirty: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UiVisibility {
    pub dashboard_summary: bool,
    pub dashboard_instances: bool,
    pub dashboard_defaults: bool,
    pub dashboard_folders: bool,
    pub dashboard_scanned: bool,
    pub kube_browser: bool,
    pub kube_editor: bool,
    pub kube_checker: bool,
    pub kube_history: bool,
    pub quests_browser: bool,
    pub quests_editor: bool,
    pub quests_assets: bool,
    pub mods_browser: bool,
    pub mods_jars: bool,
    pub items_browser: bool,
    pub pack_bisect: bool,
    pub pack_sdrp: bool,
    pub pack_fancymenu: bool,
}

impl UiVisibility {
    fn default_on() -> Self {
        Self {
            dashboard_summary: true,
            dashboard_instances: true,
            dashboard_defaults: true,
            dashboard_folders: true,
            dashboard_scanned: true,
            kube_browser: true,
            kube_editor: true,
            kube_checker: true,
            kube_history: true,
            quests_browser: true,
            quests_editor: true,
            quests_assets: true,
            mods_browser: true,
            mods_jars: true,
            items_browser: true,
            pack_bisect: true,
            pack_sdrp: true,
            pack_fancymenu: true,
        }
    }
}
#[derive(Debug, Clone)]
enum FsTreeAction {
    OpenFile(usize),
    OpenInEditor(PathBuf),
    Reveal(PathBuf),
    Rename(PathBuf),
    Delete(PathBuf),
    NewFile { dir: PathBuf, is_config: bool },
    NewFolder(PathBuf),
    CopyPath(PathBuf),
    ExpandBranch(String),
    CollapseBranch(String),
}

#[derive(Debug, Clone)]
struct FsTreeMenuState {
    rename_path: Option<PathBuf>,
    rename_text: String,
    new_item_dir: Option<PathBuf>,
    new_item_name: String,
    new_item_is_folder: bool,
    new_item_is_config: bool, // config vs kubejs default extension
}

impl Default for FsTreeMenuState {
    fn default() -> Self {
        Self {
            rename_path: None,
            rename_text: String::new(),
            new_item_dir: None,
            new_item_name: String::new(),
            new_item_is_folder: false,
            new_item_is_config: false,
        }
    }
}

fn open_in_external_editor(command_template: &str, path: &Path) -> Result<(), String> {
    let cmd = command_template.trim();
    if cmd.is_empty() {
        return Err("No external editor command set. Configure it in Settings > Editor.".into());
    }
    let path_s = path.display().to_string();
    let full = if cmd.contains("{path}") {
        cmd.replace("{path}", &path_s)
    } else {
        format!("{} {}", cmd, shell_quote_path(&path_s))
    };
    #[cfg(target_os = "windows")]
    let mut c = { let mut x = std::process::Command::new("cmd"); x.args(["/C", &full]); x };
    #[cfg(not(target_os = "windows"))]
    let mut c = { let mut x = std::process::Command::new("sh"); x.args(["-lc", &full]); x };
    c.spawn().map(|_| ()).map_err(|e| format!("Failed to launch editor: {e}"))
}

fn shell_quote_path(s: &str) -> String {
    if cfg!(target_os = "windows") {
        format!("\"{}\"", s.replace('"', "\\\""))
    } else {
        format!("'{}'", s.replace('\'', "'\"'\"'"))
    }
}

fn copy_to_clipboard_text(ctx: &egui::Context, text: &str) {
    ctx.copy_text(text.to_string());
}

#[derive(Default, Clone)]
struct ConfigTreeNode {
    children: std::collections::BTreeMap<String, ConfigTreeNode>,
    file_idx: Option<usize>,
    dir_path: Option<PathBuf>, // for folder context actions
}

#[derive(Default, Clone)]
struct KubeTreeNode {
    children: std::collections::BTreeMap<String, KubeTreeNode>,
    file_idx: Option<usize>,
    dir_path: Option<PathBuf>,
}

fn insert_kube_tree_path(node: &mut KubeTreeNode, parts: &[&str], file_idx: usize, dir_path: &Path) {
    if parts.is_empty() { return; }
    if parts.len() == 1 {
        let entry = node.children.entry(parts[0].to_string()).or_default();
        entry.file_idx = Some(file_idx);
        return;
    }
    let first = parts[0].to_string();
    let entry = node.children.entry(first.clone()).or_default();
    let next_dir = dir_path.join(&first);
    if entry.dir_path.is_none() { entry.dir_path = Some(next_dir.clone()); }
    insert_kube_tree_path(entry, &parts[1..], file_idx, &next_dir);
}

fn ensure_kube_dir_path(node: &mut KubeTreeNode, parts: &[&str], dir_path: &Path) {
    if parts.is_empty() { return; }
    let first = parts[0].to_string();
    let entry = node.children.entry(first.clone()).or_default();
    let next_dir = dir_path.join(&first);
    if entry.dir_path.is_none() { entry.dir_path = Some(next_dir.clone()); }
    ensure_kube_dir_path(entry, &parts[1..], &next_dir);
}

fn insert_config_tree_path(node: &mut ConfigTreeNode, parts: &[&str], file_idx: usize, dir_path: &Path) {
    if parts.is_empty() { return; }
    if parts.len() == 1 {
        let entry = node.children.entry(parts[0].to_string()).or_default();
        entry.file_idx = Some(file_idx);
        return;
    }
    let first = parts[0].to_string();
    let entry = node.children.entry(first.clone()).or_default();
    if entry.dir_path.is_none() {
        entry.dir_path = Some(dir_path.join(&first));
    }
    insert_config_tree_path(entry, &parts[1..], file_idx, &dir_path.join(&first));
}

fn count_config_tree_files(node: &ConfigTreeNode) -> usize {
    let mut n = if node.file_idx.is_some() { 1 } else { 0 };
    for c in node.children.values() { n += count_config_tree_files(c); }
    n
}

fn config_file_icon(name: &str) -> &'static str {
    let lower = name.to_lowercase();
    let ext = lower.rsplit('.').next().unwrap_or("");
    match ext {
        "toml" => "⚙",
        "json" | "json5" | "mcmeta" => "{}",
        "yaml" | "yml" => "≡",
        "cfg" | "conf" | "ini" | "properties" => "⚙",
        "txt" | "md" | "log" => "🗎",
        "js" | "ts" => "JS",
        "xml" => "<>",
        "png" | "jpg" | "jpeg" | "gif" | "webp" => "🖼",
        "jar" | "zip" => "📦",
        "nbt" | "snbt" => "N",
        "lang" => "🌐",
        _ => "•",
    }
}

fn render_config_tree_ui(
    ui: &mut egui::Ui,
    node: &ConfigTreeNode,
    files: &[ConfigFileEntry],
    selected: Option<usize>,
    dirty: bool,
    open_idx: &mut Option<usize>,
    filter_active: bool,
    depth: usize,
    parent_id: &str,
    bulk_action: Option<bool>,
    branch_action: &Option<(String, bool)>,
    actions: &mut Vec<FsTreeAction>,
    menu_state: &mut FsTreeMenuState,
) {
    let mut dirs: Vec<(&String, &ConfigTreeNode)> = node.children.iter().collect();
    dirs.sort_by(|a, b| {
        let a_dir = !a.1.children.is_empty();
        let b_dir = !b.1.children.is_empty();
        b_dir.cmp(&a_dir).then(a.0.to_lowercase().cmp(&b.0.to_lowercase()))
    });

    for (name, child) in dirs {
        let is_dir = !child.children.is_empty();
        let id = format!("{}/{}", parent_id, name);
        if is_dir {
            let dir_path = child.dir_path.clone().or_else(|| {
                // derive from any descendant file
                fn find_file(n: &ConfigTreeNode, files: &[ConfigFileEntry]) -> Option<PathBuf> {
                    if let Some(i) = n.file_idx { return files.get(i).map(|f| f.path.clone()); }
                    for c in n.children.values() { if let Some(p) = find_file(c, files) { return Some(p); } }
                    None
                }
                find_file(child, files).and_then(|p| {
                    // walk up until parent name matches
                    let mut cur = p.parent().map(|x| x.to_path_buf());
                    while let Some(c) = cur.clone() {
                        if c.file_name().and_then(|s| s.to_str()) == Some(name.as_str()) { return Some(c); }
                        cur = c.parent().map(|x| x.to_path_buf());
                    }
                    None
                })
            });

            let header = format!("📁 {}", name);
            let default_open = filter_active || depth <= 1;
            let mut ch = egui::CollapsingHeader::new(egui::RichText::new(header).monospace())
                .id_salt(("cfg_tree_dir", id.as_str()))
                .default_open(default_open);
            if let Some(force) = bulk_action {
                let cid = ui.make_persistent_id(("cfg_tree_dir", id.as_str()));
                egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), cid, default_open).set_open(force);
                ch = ch.open(Some(force));
            }
            if let Some((bid, force)) = branch_action {
                if id == *bid || id.starts_with(&(bid.clone() + "/")) {
                    let cid = ui.make_persistent_id(("cfg_tree_dir", id.as_str()));
                    egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), cid, default_open).set_open(*force);
                    ch = ch.open(Some(*force));
                }
            }
            let resp = ch.show(ui, |ui| {
                // inline rename/create inside this folder
                if menu_state.rename_path.as_ref() == dir_path.as_ref() && dir_path.is_some() {
                    let is_new_folder = menu_state.new_item_dir.as_ref() == dir_path.as_ref() && menu_state.new_item_is_folder;
                    ui.horizontal(|ui| {
                        ui.label(if is_new_folder { "Name folder:" } else { "Rename folder:" });
                        let resp = ui.text_edit_singleline(&mut menu_state.rename_text);
                        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if ui.small_button("Apply").clicked() || enter { actions.push(FsTreeAction::Rename(dir_path.clone().unwrap())); }
                        if ui.small_button("Cancel").clicked() { menu_state.rename_path = None; menu_state.rename_text.clear(); menu_state.new_item_dir = None; }
                    });
                }
                if menu_state.new_item_dir.as_ref() == dir_path.as_ref() && dir_path.is_some() {
                    let kind = if menu_state.new_item_is_folder { "folder" } else { "file" };
                    ui.horizontal(|ui| {
                        ui.label(format!("New {kind}:"));
                        ui.text_edit_singleline(&mut menu_state.new_item_name);
                        if ui.small_button("Create").clicked() {
                            if let Some(dp) = &dir_path { actions.push(if menu_state.new_item_is_folder { FsTreeAction::NewFolder(dp.clone()) } else { FsTreeAction::NewFile { dir: dp.clone(), is_config: true } }); }
                        }
                        if ui.small_button("Cancel").clicked() { menu_state.new_item_dir = None; menu_state.new_item_name.clear(); }
                    });
                }

                if let Some(idx) = child.file_idx {
                    if let Some(f) = files.get(idx) {
                        let is_sel = selected == Some(idx);
                        let is_dirty = is_sel && dirty;
                        let icon = config_file_icon(name);
                        let mut label = format!("{} {}", icon, name);
                        if is_dirty { label.push_str(" *"); }
                        let rich = if is_sel {
                            egui::RichText::new(label).monospace().strong().color(egui::Color32::from_rgb(140, 220, 180))
                        } else {
                            egui::RichText::new(label).monospace()
                        };
                        let row = ui.selectable_label(is_sel, rich);
                        if row.clicked() { *open_idx = Some(idx); }
                        row.context_menu(|ui| {
                            if ui.button("Open").clicked() { actions.push(FsTreeAction::OpenFile(idx)); ui.close_menu(); }
                            if ui.button("Open in external editor").clicked() { actions.push(FsTreeAction::OpenInEditor(f.path.clone())); ui.close_menu(); }
                            if ui.button("Open file location").clicked() { actions.push(FsTreeAction::Reveal(f.path.clone())); ui.close_menu(); }
                            ui.separator();
                            if ui.button("Rename...").clicked() { menu_state.rename_path = Some(f.path.clone()); menu_state.rename_text = name.to_string(); ui.close_menu(); }
                            if ui.button("Delete").clicked() { actions.push(FsTreeAction::Delete(f.path.clone())); ui.close_menu(); }
                            ui.separator();
                            if ui.button("Copy path").clicked() { actions.push(FsTreeAction::CopyPath(f.path.clone())); ui.close_menu(); }
                        });
                        if menu_state.rename_path.as_ref() == Some(&f.path) {
                            ui.horizontal(|ui| {
                                ui.label("Rename:");
                                let resp = ui.text_edit_singleline(&mut menu_state.rename_text);
                                let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                let old_name = f.path.file_name().and_then(|s| s.to_str()).unwrap_or("");
                                let new_name = menu_state.rename_text.trim();
                                let ext_changed = std::path::Path::new(old_name).extension() != std::path::Path::new(new_name).extension();
                                if ext_changed {
                                    ui.colored_label(egui::Color32::from_rgb(255, 190, 120), "Changing extension may break the file.");
                                }
                                if ui.small_button("Apply").clicked() || enter { actions.push(FsTreeAction::Rename(f.path.clone())); }
                                if ui.small_button("Cancel").clicked() { menu_state.rename_path = None; menu_state.rename_text.clear(); }
                            });
                        }
                    }
                }
                render_config_tree_ui(ui, child, files, selected, dirty, open_idx, filter_active, depth + 1, &id, bulk_action, branch_action, actions, menu_state);
            });
            resp.header_response.context_menu(|ui| {
                if let Some(dp) = &dir_path {
                    if ui.button("New file here").clicked() { actions.push(FsTreeAction::NewFile { dir: dp.clone(), is_config: true }); ui.close_menu(); }
                    if ui.button("New folder here").clicked() { actions.push(FsTreeAction::NewFolder(dp.clone())); ui.close_menu(); }
                    ui.separator();
                    if ui.button("Open folder location").clicked() { actions.push(FsTreeAction::Reveal(dp.clone())); ui.close_menu(); }
                    if ui.button("Copy folder path").clicked() { actions.push(FsTreeAction::CopyPath(dp.clone())); ui.close_menu(); }
                }
                ui.separator();
                if ui.button("Expand this folder").clicked() { actions.push(FsTreeAction::ExpandBranch(id.clone())); ui.close_menu(); }
                if ui.button("Collapse this folder").clicked() { actions.push(FsTreeAction::CollapseBranch(id.clone())); ui.close_menu(); }
                if let Some(dp) = &dir_path {
                    ui.separator();
                    if ui.button("Rename folder...").clicked() { menu_state.rename_path = Some(dp.clone()); menu_state.rename_text = name.to_string(); ui.close_menu(); }
                    if ui.button("Delete folder").clicked() { actions.push(FsTreeAction::Delete(dp.clone())); ui.close_menu(); }
                }
            });
        } else if let Some(idx) = child.file_idx {
            if let Some(f) = files.get(idx) {
                let is_sel = selected == Some(idx);
                let is_dirty = is_sel && dirty;
                let icon = config_file_icon(name);
                let mut label = format!("{} {}", icon, name);
                if is_dirty { label.push_str(" *"); }
                let rich = if is_sel {
                    egui::RichText::new(label).monospace().strong().color(egui::Color32::from_rgb(140, 220, 180))
                } else {
                    egui::RichText::new(label).monospace()
                };
                let row = ui.selectable_label(is_sel, rich);
                if row.clicked() { *open_idx = Some(idx); }
                row.context_menu(|ui| {
                    if ui.button("Open").clicked() { actions.push(FsTreeAction::OpenFile(idx)); ui.close_menu(); }
                    if ui.button("Open in external editor").clicked() { actions.push(FsTreeAction::OpenInEditor(f.path.clone())); ui.close_menu(); }
                    if ui.button("Open file location").clicked() { actions.push(FsTreeAction::Reveal(f.path.clone())); ui.close_menu(); }
                    ui.separator();
                    if ui.button("Rename...").clicked() { menu_state.rename_path = Some(f.path.clone()); menu_state.rename_text = name.to_string(); ui.close_menu(); }
                    if ui.button("Delete").clicked() { actions.push(FsTreeAction::Delete(f.path.clone())); ui.close_menu(); }
                    ui.separator();
                    if ui.button("Copy path").clicked() { actions.push(FsTreeAction::CopyPath(f.path.clone())); ui.close_menu(); }
                });
                if menu_state.rename_path.as_ref() == Some(&f.path) {
                    ui.horizontal(|ui| {
                        ui.label("Rename:");
                        ui.text_edit_singleline(&mut menu_state.rename_text);
                        if ui.small_button("Apply").clicked() { actions.push(FsTreeAction::Rename(f.path.clone())); }
                        if ui.small_button("Cancel").clicked() { menu_state.rename_path = None; menu_state.rename_text.clear(); }
                    });
                }
            }
        }
    }
}

impl PackBenchApp {
    pub fn new(_cc: &eframe::CreationContext<'_>, modpack_path: Option<PathBuf>) -> Self {
        let app_state = AppState::load();
        let mut app = Self {
            tab: if app_state.remember_last_tab { serde_json::from_value(serde_json::Value::String(app_state.last_tab.clone())).unwrap_or(Tab::Dashboard) } else { Tab::Dashboard },
            theme: ThemeMode::Dark,
            modpack_path_input: modpack_path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            modpack: None,
            status: "Point at a modpack instance folder to begin.".to_string(),
            instance_library: InstanceLibrary::load(),
            scanned_instances: Vec::new(),
            new_folder_input: String::new(),
            kube_project: None,
            selected_script: None,
            script_text: String::new(),
            script_dirty: false,
            open_script_tabs: Vec::new(),
            kube_max_open_tabs: 8,
            kube_zebra_stripes: false,
            script_filter: String::new(),
            script_kind_filter: None,
            new_script_name: String::new(),
            new_script_kind: ScriptKind::Server,
            kube_undo: Vec::new(),
            kube_redo: Vec::new(),
            kube_action_log: Vec::new(),
            kube_history_limit: 100,
            kube_log_retention_minutes: 120,
            kube_last_edit_at: None,
            kube_last_snapshot_text: String::new(),
            kube_show_shoots: false,
            kube_shoot_filter: String::new(),
            kube_show_find_replace: false,
            kube_find_query: String::new(),
            kube_replace_query: String::new(),
            kube_last_find_idx: None,
            kube_auto_indent: true,
            ui: UiVisibility::default_on(),
            quest_files: Vec::new(),
            selected_quest_file: None,
            selected_quest: None,
            quest_filter: String::new(),
            quest_editor_raw: String::new(),
            quest_editor_dirty: false,
            quest_message: String::new(),
            quest_edit_mode: QuestEditMode::Visual,
            show_code_editor: false,
            show_quest_map: true,
            selected_task: None,
            selected_reward: None,
            selected_reward_table_entry: None,
            allow_lang_key_overwrite: false,
            mod_entries: Vec::new(),
            jar_mods: Vec::new(),
            mod_filter: String::new(),
            show_jars: false,
            mod_index: ModIndex::default(),
            mod_sort: ModSort::Name,
            mod_sort_desc: false,
            mod_detail_id: None,
            mod_detail_filter: String::new(),
            mod_detail_tab: "items".to_string(),
            selected_mod_id: None,
            selected_mod_namespace: None,
            item_filter: String::new(),
            group_by_namespace: true,
            item_grid_scale: 1.0,
            items_cache_key: String::new(),
            items_cache: Vec::new(),
            selected_item_popup: None,
            mod_scan_db: {
                let p = app_state.mod_db_path.trim().to_string();
                if p.is_empty() { ModCacheDb::open_default().ok() } else { ModCacheDb::open_path(std::path::PathBuf::from(p)).ok() }
            },
            mod_scan_status: String::new(),
            db_rows: Vec::new(),
            db_stats: crate::modpack::db::DbStats::default(),
            db_filter: String::new(),
            db_status: String::new(),
            crash_logs: Vec::new(),
            selected_crash_log: None,
            crash_log_text: String::new(),
            crash_log_filter: String::new(),
            crash_logs_last_refresh: None,
            crash_logs_auto_refresh: true,
            crash_logs_tail: false,
            probejs_ids: Vec::new(),
            probejs_last_scan: None,
            probejs_scan_path: None,
            lsp_client: None,
            lsp_rx: None,
            lsp_status: "LSP: not started".to_string(),
            lsp_command: "typescript-language-server --stdio".to_string(),
            lsp_enabled: true,
            lsp_doc_version: 1,
            lsp_open_uri: None,
            lsp_open_path: None,
            lsp_diagnostics: std::collections::BTreeMap::new(),
            lsp_last_change_at: None,
            lsp_last_sent_change_at: None,
            quest_asset_filter: String::new(),
            sidebar_anim: if app_state.sidebar_expanded { 1.0 } else { 0.0 },
            sidebar_hover_active: false,
            app_state,
            icon_texture_cache: std::collections::HashMap::new(),
            icon_jobs_queued: std::collections::HashSet::new(),
            icon_rx: None,
            icon_loading_total: 0,
            icon_loading_done: 0,
            is_loading_modpack: false,
            selected_quest_image: None,

            pack_tool_status: String::new(),
            sdrp_path: String::new(),
            sdrp_text: String::new(),
            sdrp_dirty: false,
            bhmenu_path: String::new(),
            bhmenu_partner_id: String::new(),
            bhmenu_pack_id: String::new(),
            bhmenu_raw_text: String::new(),
            bhmenu_dirty: false,
            fancymenu_files: Vec::new(),
            selected_fancymenu_file: None,
            fancymenu_file_text: String::new(),
            fancymenu_file_dirty: false,

            config_project: ConfigProject::default(),
            selected_config: None,
            config_text: String::new(),
            config_dirty: false,
            config_filter: String::new(),
            config_source_filter: ConfigSourceFilter::All,
            config_tree_menu: FsTreeMenuState::default(),
            kube_tree_menu: FsTreeMenuState::default(),
            config_tree_bulk_action: None,
            config_tree_branch_action: None,
            kube_tree_bulk_action: None,
            kube_tree_branch_action: None,
            pending_delete_path: None,
        };

        app.refresh_scanned_instances();
        if let Some(p) = modpack_path {
            let _ = app.load_modpack(&p);
        } else if app.app_state.resume_last_project && !app.app_state.last_modpack_path.trim().is_empty() {
            let p = PathBuf::from(app.app_state.last_modpack_path.trim());
            if p.exists() {
                app.modpack_path_input = app.app_state.last_modpack_path.clone();
                let _ = app.load_modpack(&p);
            }
        }
        app
    }

    fn load_modpack(&mut self, path: &Path) -> Result<()> {
        self.is_loading_modpack = true;
        self.status = format!("Loading modpack: {} ...", path.display());
        let res = (|| -> Result<()> {
            let mp = Modpack::discover(path).context("discover modpack")?;
            self.status = format!("Loaded modpack: {}", mp.name());

            // kubejs
            self.kube_project = mp.kubejs.as_ref().map(|p| scan_kubejs(p).unwrap_or_else(|_| KubeJsProject { root: p.clone(), scripts: vec![] }));
            self.selected_script = None;
            self.script_text.clear();
            self.script_dirty = false;
            self.open_script_tabs.clear();
            self.kube_undo.clear();
            self.kube_redo.clear();
            self.kube_last_snapshot_text.clear();
            self.kube_last_edit_at = None;

            // quests
            self.quest_files = mp.ftbquests.as_ref()
                .map(|p| load_quests_dir(p).unwrap_or_default())
                .unwrap_or_default();
            // default to first chapter
            self.selected_quest_file = self.quest_files.iter().position(|f| f.kind == QuestFileKind::Chapter).or(if self.quest_files.is_empty(){None}else{Some(0)});
            self.selected_quest = None;
            self.selected_task = None;
            self.selected_reward = None;
            self.selected_quest_image = None;
            self.quest_editor_raw.clear();
            self.quest_editor_dirty = false;
            self.reload_selected_quest_editor();

            // mods
            self.mod_entries = mp.modlist_html.as_ref()
                .and_then(|p| parse_modlist_html(p).ok())
                .unwrap_or_default();
            self.jar_mods = mp.mods_dir.as_ref()
                .and_then(|p| scan_mods_dir(p).ok())
                .unwrap_or_default();
            self.mod_index = ModIndex::build(&self.mod_entries, &self.jar_mods, mp.kubejs.as_deref());
            self.selected_mod_id = None;
            self.item_filter.clear();
            self.icon_texture_cache.clear();
            self.icon_jobs_queued.clear();
            self.icon_loading_total = 0;
            self.icon_loading_done = 0;
            self.enrich_mod_index_from_cache(false);

            self.modpack = Some(mp.clone());
            self.app_state.last_modpack_path = self.modpack_path_input.trim().trim_matches('"').to_string();
            if self.app_state.last_modpack_path.is_empty() {
                self.app_state.last_modpack_path = mp.root.display().to_string();
            }
            let _ = self.app_state.save();
            self.refresh_pack_tools(&mp);
            self.refresh_config_project();
            self.kickoff_icon_preload();
            Ok(())
        })();
        self.is_loading_modpack = false;
        res
    }

    fn enrich_mod_index_from_cache(&mut self, force_scan_missing: bool) {
        let db_path = self.mod_scan_db.as_ref().map(|d| d.path.display().to_string()).unwrap_or_else(|| "(no db)".to_string());
        let mut scans: Vec<crate::modpack::db::CachedJarScan> = Vec::new();
        let mut scanned = 0usize;
        let mut cached = 0usize;
        let mut errors = 0usize;

        let jar_mods = self.jar_mods.clone();
        if let Some(db) = self.mod_scan_db.as_ref() {
            for jar in &jar_mods {
                let mod_id = jar.mod_id.clone().or_else(|| jar.name.clone()).unwrap_or_else(|| jar.jar_path.file_stem().and_then(|s| s.to_str()).unwrap_or("unknown").to_string());
                let fp = match crate::modpack::db::ModCacheDb::fingerprint_for_path(&jar.jar_path) {
                    Ok(v) => v,
                    Err(_) => { errors += 1; continue; }
                };
                let mut scan = match db.get_cached_scan(&fp) {
                    Ok(Some(v)) => { cached += 1; v }
                    Ok(None) if force_scan_missing => {
                        match crate::modpack::jar_scan::scan_jar_contents(&jar.jar_path, &mod_id) {
                            Ok(mut v) => {
                                if v.mod_id.is_empty() { v.mod_id = mod_id.clone(); }
                                match db.store_scan(&fp, &jar.jar_path, jar, &v) {
                                    Ok(true) => { scanned += 1; }
                                    Ok(false) => { /* empty scan (no items/assets/names) not stored */ }
                                    Err(_) => { errors += 1; }
                                }
                                v
                            }
                            Err(_) => { errors += 1; continue; }
                        }
                    }
                    Ok(None) => continue,
                    Err(_) => { errors += 1; continue; }
                };
                if scan.mod_id.is_empty() { scan.mod_id = mod_id.clone(); }
                scans.push(scan);
            }
        } else {
            self.mod_scan_status = "Cache DB unavailable.".into();
            return;
        }

        for scan in &scans { self.apply_cached_scan_to_index(scan); }
        self.mod_index.rebuild_from_current();
        self.mod_scan_status = format!("Mod cache: {} from cache, {} scanned now, {} errors. DB: {}", cached, scanned, errors, db_path);
    }

    fn force_rescan_selected_mod(&mut self) {
        let Some(sel) = self.mod_detail_id.clone().or(self.selected_mod_id.clone()) else {
            self.mod_scan_status = "Select a mod first (Details/Open items).".into();
            return;
        };
        let target = sel.to_lowercase();
        let mut did = false;
        let mut scans: Vec<crate::modpack::db::CachedJarScan> = Vec::new();
        let mut err: Option<String> = None;
        let jar_mods = self.jar_mods.clone();

        if let Some(db) = self.mod_scan_db.as_ref() {
            for jar in &jar_mods {
                let mod_id = jar.mod_id.clone().or_else(|| jar.name.clone()).unwrap_or_default().to_lowercase();
                let jar_name = jar.jar_path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
                if mod_id != target && !mod_id.contains(&target) && !jar_name.contains(&target) { continue; }
                let fp = match crate::modpack::db::ModCacheDb::fingerprint_for_path(&jar.jar_path) {
                    Ok(v) => v, Err(_) => continue
                };
                match crate::modpack::jar_scan::scan_jar_contents(&jar.jar_path, &jar.mod_id.clone().unwrap_or_else(|| sel.clone())) {
                    Ok(mut scan) => {
                        if scan.mod_id.is_empty() { scan.mod_id = sel.clone(); }
                        match db.store_scan(&fp, &jar.jar_path, jar, &scan) {
                            Ok(true) => { scans.push(scan); did = true; }
                            Ok(false) => { self.mod_scan_status = "Scan had no items/assets/names; nothing stored.".into(); did = true; }
                            Err(e) => { err = Some(format!("Store failed: {e:#}")); break; }
                        }
                    }
                    Err(e) => { err = Some(format!("Rescan failed for {}: {e:#}", jar.jar_path.display())); break; }
                }
            }
        } else {
            self.mod_scan_status = "Cache DB unavailable.".into();
            return;
        }

        if let Some(e) = err { self.mod_scan_status = e; return; }
        for scan in &scans { self.apply_cached_scan_to_index(scan); }
        if did {
            self.mod_index.rebuild_from_current();
            self.mod_scan_status = format!("Force rescanned mod '{}' and updated cache.", sel);
        } else {
            self.mod_scan_status = format!("No matching jar found for '{}'.", sel);
        }
    }

    fn apply_cached_scan_to_index(&mut self, scan: &crate::modpack::db::CachedJarScan) {
        let mod_id = if scan.mod_id.is_empty() { "unknown".to_string() } else { scan.mod_id.clone() };
        self.mod_index.namespaces_seen.insert(mod_id.clone());
        let entry = self.mod_index.items_by_mod.entry(mod_id.clone()).or_default();
        for id in &scan.item_ids { entry.insert(id.clone()); }
        for (id, name) in &scan.item_names { self.mod_index.item_names.insert(id.clone(), name.clone()); }
        for (id, paths) in &scan.item_assets {
            let e = self.mod_index.item_assets.entry(id.clone()).or_default();
            for p in paths { if !e.iter().any(|x| x == p) { e.push(p.clone()); } }
        }
        // ensure mod record exists
        if !self.mod_index.by_mod_id.contains_key(&mod_id.to_lowercase()) {
            self.mod_index.mods.push(crate::modpack::index::ModRecord {
                mod_id: mod_id.clone(),
                name: scan.name.clone().unwrap_or_else(|| mod_id.clone()),
                version: scan.version.clone(),
                source: crate::modpack::index::ModSource::Jar,
                ..Default::default()
            });
        }
    }

    fn persist_instance_library(&mut self) {
        if let Err(e) = self.instance_library.save() {
            self.status = format!("Failed to save instance library: {e:#}");
        }
    }



    fn refresh_scanned_instances(&mut self) {
        let mut seen = std::collections::BTreeSet::new();
        let mut out = Vec::new();
        let folders = self.instance_library.folders.clone();
        for folder in folders {
            for inst in instances::scan_folder(&folder) {
                let key = inst.path.trim().to_string();
                if seen.insert(key.clone()) {
                    out.push(inst);
                }
            }
        }
        out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.path.cmp(&b.path)));
        self.scanned_instances = out;
    }

    fn open_instance_path(&mut self, path: &str) {
        let p = PathBuf::from(path.trim());
        self.modpack_path_input = path.trim().to_string();
        match self.load_modpack(&p) {
            Ok(_) => {}
            Err(e) => self.status = format!("Failed to load: {e:#}"),
        }
    }

    fn save_current_as_instance(&mut self) {
        let raw = self.modpack_path_input.trim().trim_matches('"').to_string();
        if raw.is_empty() {
            self.status = "Enter or load an instance path first.".into();
            return;
        }
        let p = PathBuf::from(&raw);
        if !p.exists() {
            self.status = format!("Path does not exist: {}", raw);
            return;
        }
        let name = if let Some(mp) = &self.modpack {
            if mp.root == p || mp.minecraft == p {
                mp.name()
            } else {
                instances::instance_name(&p)
            }
        } else {
            instances::instance_name(&p)
        };
        let added = self.instance_library.add_saved(name.clone(), raw.clone());
        self.persist_instance_library();
        self.status = if added {
            format!("Saved instance: {}", name)
        } else {
            format!("Updated saved instance: {}", name)
        };
    }

    fn pick_and_add_folder(&mut self) {
        if let Some(folder) = rfd::FileDialog::new().pick_folder() {
            let path = folder.display().to_string();
            let added = self.instance_library.add_folder(path.clone());
            self.refresh_scanned_instances();
            self.persist_instance_library();
            let count = instances::scan_folder(&path).len();
            self.status = if added {
                format!("Added folder ({} instance(s) found): {}", count, path)
            } else {
                format!("Folder already saved ({} instance(s) found): {}", count, path)
            };
        }
    }

    fn add_folder_from_input(&mut self) {
        let raw = self.new_folder_input.trim().trim_matches('"').to_string();
        if raw.is_empty() {
            self.status = "Enter a folder path first.".into();
            return;
        }
        let p = PathBuf::from(&raw);
        if !p.is_dir() {
            self.status = format!("Not a folder: {}", raw);
            return;
        }
        let added = self.instance_library.add_folder(raw.clone());
        self.refresh_scanned_instances();
        self.persist_instance_library();
        let count = instances::scan_folder(&raw).len();
        self.new_folder_input.clear();
        self.status = if added {
            format!("Added folder ({} instance(s) found): {}", count, raw)
        } else {
            format!("Folder already saved ({} instance(s) found): {}", count, raw)
        };
    }

    fn pick_modpack_folder(&mut self) {
        if let Some(folder) = rfd::FileDialog::new().pick_folder() {
            self.modpack_path_input = folder.display().to_string();
            match self.load_modpack(&folder) {
                Ok(_) => {}
                Err(e) => self.status = format!("Failed to load modpack: {e:#}"),
            }
        }
    }

    fn selected_script_path(&self) -> Option<PathBuf> {
        let proj = self.kube_project.as_ref()?;
        let idx = self.selected_script?;
        proj.scripts.get(idx).map(|s| s.path.clone())
    }

    fn kube_sync_active_tab(&mut self) {
        let Some(active) = self.selected_script else { return; };
        if let Some(tab) = self.open_script_tabs.iter_mut().find(|t| t.script_idx == active) {
            tab.text = self.script_text.clone();
            tab.dirty = self.script_dirty;
        } else {
            self.open_script_tabs.push(OpenScriptTab {
                script_idx: active,
                text: self.script_text.clone(),
                dirty: self.script_dirty,
            });
            self.kube_enforce_tab_limit();
        }
    }

    fn lsp_poll(&mut self) {
        let Some(rx) = self.lsp_rx.as_ref() else { return; };
        let mut events = Vec::new();
        while let Ok(ev) = rx.try_recv() { events.push(ev); }
        for ev in events {
            match ev {
                crate::lsp::LspEvent::Status(s) => self.lsp_status = s,
                crate::lsp::LspEvent::Error(s) => {
                    self.lsp_status = format!("LSP error: {}", s);
                    self.lsp_client = None;
                    self.lsp_open_uri = None;
                }
                crate::lsp::LspEvent::Diagnostics { uri, items } => {
                    self.lsp_diagnostics.insert(uri, items);
                }
            }
        }
    }

    fn lsp_root(&self) -> Option<PathBuf> {
        if let Some(mp) = &self.modpack {
            if let Some(k) = &mp.kubejs { return Some(k.clone()); }
            return Some(mp.root.clone());
        }
        None
    }

    fn lsp_start(&mut self) {
        self.lsp_stop();
        let Some(root) = self.lsp_root() else {
            self.lsp_status = "LSP: load a modpack first".into();
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        match crate::lsp::LspClient::spawn(&self.lsp_command, &root, tx) {
            Ok(client) => {
                self.lsp_status = format!("LSP running: {}", self.lsp_command);
                self.lsp_client = Some(client);
                self.lsp_rx = Some(rx);
                self.lsp_enabled = true;
                // open current file if any
                self.lsp_sync_current_file(true);
            }
            Err(e) => {
                self.lsp_status = format!("LSP start failed: {e:#}");
                self.lsp_client = None;
                self.lsp_rx = None;
                self.lsp_enabled = false;
            }
        }
    }

    fn lsp_stop(&mut self) {
        if let Some(mut c) = self.lsp_client.take() {
            c.shutdown();
        }
        self.lsp_rx = None;
        self.lsp_open_uri = None;
        self.lsp_open_path = None;
        self.lsp_enabled = false;
        self.lsp_status = "LSP: stopped".into();
    }

    fn lsp_current_path(&self) -> Option<PathBuf> {
        let proj = self.kube_project.as_ref()?;
        let idx = self.selected_script?;
        proj.scripts.get(idx).map(|s| s.path.clone())
    }

    fn lsp_sync_current_file(&mut self, force_open: bool) {
        if !self.lsp_enabled { return; }
        let Some(path) = self.lsp_current_path() else { return; };
        if crate::lsp::language_id_for_path(&path).is_none() { return; }
        let uri = crate::lsp::path_to_file_uri(&path);
        let text = self.script_text.clone();

        let need_open = force_open || self.lsp_open_uri.as_ref() != Some(&uri);
        if need_open {
            // Close previous doc if different
            if let Some(prev) = self.lsp_open_uri.clone() {
                if prev != uri {
                    if let Some(prev_path) = self.lsp_open_path.clone() {
                        if let Some(client) = self.lsp_client.as_mut() { let _ = client.did_close(&prev_path); }
                    }
                }
            }
            if let Some(client) = self.lsp_client.as_mut() {
                match client.did_open(&path, &text) {
                    Ok(_) => {
                        self.lsp_open_uri = Some(uri.clone());
                        self.lsp_open_path = Some(path.clone());
                        self.lsp_doc_version = 1;
                        self.lsp_last_sent_change_at = Some(std::time::Instant::now());
                        self.lsp_status = format!("LSP opened {}", path.file_name().and_then(|s| s.to_str()).unwrap_or("file"));
                    }
                    Err(e) => {
                        self.lsp_status = format!("LSP didOpen failed: {e:#}");
                    }
                }
            }
        } else {
            // change (debounced)
            let due = match (self.lsp_last_change_at, self.lsp_last_sent_change_at) {
                (Some(changed), Some(sent)) => changed > sent && changed.elapsed() >= std::time::Duration::from_millis(500),
                (Some(changed), None) => changed.elapsed() >= std::time::Duration::from_millis(500),
                _ => false,
            };
            if !due { return; }
            self.lsp_doc_version = self.lsp_doc_version.saturating_add(1);
            let ver = self.lsp_doc_version;
            if let Some(client) = self.lsp_client.as_mut() {
                match client.did_change(&path, &text, ver) {
                    Ok(_) => self.lsp_last_sent_change_at = Some(std::time::Instant::now()),
                    Err(e) => self.lsp_status = format!("LSP didChange failed: {e:#}"),
                }
            }
        }
    }

    fn lsp_uri_to_open_path(&self, _uri: &str) -> Option<PathBuf> {
        self.lsp_open_path.clone().or_else(|| self.lsp_current_path())
    }

    fn lsp_save_notify(&mut self) {
        if !self.lsp_enabled { return; }
        let Some(path) = self.lsp_current_path() else { return; };
        let text = self.script_text.clone();
        if let Some(client) = self.lsp_client.as_mut() {
            let _ = client.did_save(&path, &text);
        }
    }

    fn kube_enforce_tab_limit(&mut self) {
        let limit = self.kube_max_open_tabs.max(1);
        while self.open_script_tabs.len() > limit {
            // Prefer dropping a non-active, non-dirty tab; else oldest non-active; else oldest.
            let active = self.selected_script;
            let mut drop_idx = None;
            for (i, t) in self.open_script_tabs.iter().enumerate() {
                if Some(t.script_idx) != active && !t.dirty { drop_idx = Some(i); break; }
            }
            if drop_idx.is_none() {
                for (i, t) in self.open_script_tabs.iter().enumerate() {
                    if Some(t.script_idx) != active { drop_idx = Some(i); break; }
                }
            }
            let idx = drop_idx.unwrap_or(0);
            self.open_script_tabs.remove(idx);
        }
    }

    fn kube_open_script(&mut self, idx: usize) {
        let Some(proj) = self.kube_project.as_ref() else { return; };
        let Some(s) = proj.scripts.get(idx).cloned() else { return; };

        // Save current editor state into active tab.
        self.kube_sync_active_tab();

        if self.selected_script == Some(idx) {
            return;
        }

        // If already open, just switch to it.
        if let Some(tab) = self.open_script_tabs.iter().find(|t| t.script_idx == idx).cloned() {
            self.selected_script = Some(idx);
            self.script_text = tab.text;
            self.script_dirty = tab.dirty;
            self.kube_undo.clear();
            self.kube_redo.clear();
            self.kube_last_snapshot_text = self.script_text.clone();
            self.kube_last_edit_at = None;
            self.status = format!("Switched to {}", s.rel);
            return;
        }

        // Enforce limit before opening a new tab (keep active tab).
        let limit = self.kube_max_open_tabs.max(1);
        if self.open_script_tabs.len() >= limit {
            // Try to evict a non-active clean tab.
            if let Some(pos) = self.open_script_tabs.iter().position(|t| Some(t.script_idx) != self.selected_script && !t.dirty) {
                self.open_script_tabs.remove(pos);
            } else if let Some(pos) = self.open_script_tabs.iter().position(|t| Some(t.script_idx) != self.selected_script) {
                // Dirty non-active tab would be lost; block to avoid data loss.
                self.status = format!("Open tabs limit reached ({}). Save/close a tab first.", limit);
                return;
            } else {
                self.status = format!("Open tabs limit reached ({}).", limit);
                return;
            }
        }

        match std::fs::read_to_string(&s.path) {
            Ok(text) => {
                self.selected_script = Some(idx);
                self.script_text = text.clone();
                self.script_dirty = false;
                self.kube_undo.clear();
                self.kube_redo.clear();
                self.kube_last_snapshot_text = self.script_text.clone();
                self.kube_last_edit_at = None;
                self.open_script_tabs.push(OpenScriptTab {
                    script_idx: idx,
                    text: self.script_text.clone(),
                    dirty: false,
                });
                self.kube_enforce_tab_limit();
                self.kube_log(format!("Opened script {}", s.rel));
                self.status = format!("Opened {}", s.rel);
            }
            Err(e) => {
                self.status = format!("Failed to read {}: {e}", s.rel);
            }
        }
    }

    fn kube_close_tab(&mut self, idx: usize) {
        let was_active = self.selected_script == Some(idx);
        if was_active {
            self.kube_sync_active_tab();
        }
        if let Some(pos) = self.open_script_tabs.iter().position(|t| t.script_idx == idx) {
            // Avoid closing dirty tab silently.
            if self.open_script_tabs[pos].dirty {
                self.status = "Tab has unsaved changes. Save before closing.".into();
                self.selected_script = Some(idx);
                self.script_text = self.open_script_tabs[pos].text.clone();
                self.script_dirty = true;
                return;
            }
            self.open_script_tabs.remove(pos);
        }
        if was_active {
            if let Some(next) = self.open_script_tabs.last().cloned() {
                self.selected_script = Some(next.script_idx);
                self.script_text = next.text;
                self.script_dirty = next.dirty;
            } else {
                self.selected_script = None;
                self.script_text.clear();
                self.script_dirty = false;
            }
            self.kube_undo.clear();
            self.kube_redo.clear();
            self.kube_last_snapshot_text = self.script_text.clone();
            self.kube_last_edit_at = None;
        }
    }

    fn kube_snapshot(&self, label: impl Into<String>) -> KubeSnapshot {
        KubeSnapshot {
            script_text: self.script_text.clone(),
            script_dirty: self.script_dirty,
            label: label.into(),
            ts: std::time::SystemTime::now(),
        }
    }

    fn kube_sync_snapshot_baseline(&mut self) {
        self.kube_last_snapshot_text = self.script_text.clone();
    }

    pub fn save_current_tab_state(&mut self) {
        if !self.app_state.remember_last_tab { return; }
        let tab_name = serde_json::to_value(self.tab).ok().and_then(|v| v.as_str().map(|s| s.to_string())).unwrap_or_else(|| "dashboard".to_string());
        if self.app_state.last_tab != tab_name {
            self.app_state.last_tab = tab_name;
            let _ = self.app_state.save();
        }
    }

    fn tab_icon(tab: Tab) -> &'static str {
        match tab {
            Tab::Dashboard => "🏠",
            Tab::KubeJs => "JS",
            Tab::Configs => "⚙",
            Tab::Quests => "📜",
            Tab::Mods => "MOD", // replaced by texture in sidebar when available
            Tab::Items => "📦",
            Tab::PackTools => "🔧",
            Tab::Database => "🗄",
            Tab::CrashLogs => "📄",
            Tab::Settings => "⚙",
        }
    }

    fn tab_meta(tab: Tab) -> (&'static str, &'static str) {
        match tab {
            Tab::Dashboard => ("🏠", "Dashboard"),
            Tab::KubeJs => ("JS", "KubeJS"),
            Tab::Configs => ("⚙", "Configs"),
            Tab::Quests => ("📜", "Quests"),
            Tab::Mods => ("M", "Mods"),
            Tab::Items => ("📦", "Items / Groups"),
            Tab::PackTools => ("🛠", "Pack Tools"),
            Tab::Database => ("🗄", "Database"),
            Tab::CrashLogs => ("📄", "Logs"),
            Tab::Settings => ("⚙", "Settings"),
        }
    }

    fn ui_sidebar(&mut self, ctx: &egui::Context) {
        let collapsed_width = 52.0_f32;
        let expanded_width = 176.0_f32;
        let dt = ctx.input(|i| i.stable_dt).clamp(0.0, 0.1);

        let pointer_x = ctx.input(|i| i.pointer.hover_pos().map(|p| p.x));
        let hover_popout_enabled = self.app_state.sidebar_hover_popout;
        let hover_over_small = hover_popout_enabled && pointer_x.map(|x| x >= 0.0 && x < collapsed_width).unwrap_or(false);
        let hover_over_expanded_area = hover_popout_enabled && pointer_x.map(|x| x >= 0.0 && x < expanded_width).unwrap_or(false);
        let hover_expand = hover_over_small || (self.sidebar_hover_active && hover_over_expanded_area);
        self.sidebar_hover_active = hover_expand;

        let target = if self.app_state.sidebar_expanded || hover_expand { 1.0 } else { 0.0 };
        // Smooth animation
        let speed = 14.0_f32;
        let t = self.sidebar_anim;
        let step = (target - t).clamp(-speed * dt, speed * dt);
        self.sidebar_anim = (t + step).clamp(0.0, 1.0);
        if (self.sidebar_anim - target).abs() > 0.01 {
            ctx.request_repaint();
        }
        let anim = self.sidebar_anim;
        let width = collapsed_width + (expanded_width - collapsed_width) * anim;
        let show_labels = anim > 0.55 || self.app_state.sidebar_expanded;

        egui::SidePanel::left("main_nav_sidebar")
            .resizable(false)
            .exact_width(width)
            .frame(egui::Frame::side_top_panel(&ctx.style()).inner_margin(egui::Margin::symmetric(4, 6)))
            .show(ctx, |ui| {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add_space(2.0);
                    if ui.add(egui::Button::new(if self.app_state.sidebar_expanded { "◀" } else { "▶" }).small().min_size(egui::vec2(24.0, 24.0))).on_hover_text("Pin/unpin sidebar expanded").clicked() {
                        self.app_state.sidebar_expanded = !self.app_state.sidebar_expanded;
                        let _ = self.app_state.save();
                    }
                    if show_labels {
                        ui.label(egui::RichText::new("PackBench").strong());
                    }
                });
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(4.0);

                let tabs = [
                    Tab::Dashboard,
                    Tab::KubeJs,
                    Tab::Configs,
                    Tab::Quests,
                    Tab::Mods,
                    Tab::Items,
                    Tab::PackTools,
                    Tab::Database,
                    Tab::CrashLogs,
                    Tab::Settings,
                ];

                for tab in tabs {
                    let (icon, label) = Self::tab_meta(tab);
                    let selected = self.tab == tab;
                    let text = if show_labels { format!("{}  {}", icon, label) } else { icon.to_string() };
                    let btn = egui::Button::new(egui::RichText::new(text).monospace().size(if show_labels { 14.0 } else { 16.0 }))
                        .min_size(egui::vec2(width - 8.0, 34.0))
                        .selected(selected);
                    let resp = ui.add(btn).on_hover_text(label);
                    if resp.clicked() {
                        self.tab = tab;
                        self.save_current_tab_state();
                    }
                    ui.add_space(2.0);
                }
            });
    }

    fn kube_push_undo(&mut self, label: impl Into<String>) {
        let snap = self.kube_snapshot(label);
        self.kube_undo.push(snap);
        if self.kube_history_limit > 0 && self.kube_undo.len() > self.kube_history_limit {
            let drop = self.kube_undo.len() - self.kube_history_limit;
            self.kube_undo.drain(0..drop);
        }
        self.kube_redo.clear();
        self.kube_sync_snapshot_baseline();
    }

    fn kube_apply_snapshot(&mut self, snap: KubeSnapshot) {
        self.script_text = snap.script_text;
        self.script_dirty = snap.script_dirty;
        self.kube_sync_snapshot_baseline();
        self.kube_last_edit_at = None;
    }

    fn kube_undo_action(&mut self) {
        if let Some(snap) = self.kube_undo.pop() {
            let redo = self.kube_snapshot(format!("Redo: {}", snap.label));
            self.kube_redo.push(redo);
            let label = snap.label.clone();
            self.kube_apply_snapshot(snap);
            self.status = format!("Undid: {}", label);
            self.kube_log(format!("Undo: {}", label));
        } else {
            self.status = "Nothing to undo.".into();
        }
    }

    fn kube_redo_action(&mut self) {
        if let Some(snap) = self.kube_redo.pop() {
            let undo = self.kube_snapshot(format!("Undo: {}", snap.label));
            self.kube_undo.push(undo);
            let label = snap.label.clone();
            self.kube_apply_snapshot(snap);
            self.status = format!("Redid: {}", label);
            self.kube_log(format!("Redo: {}", label));
        } else {
            self.status = "Nothing to redo.".into();
        }
    }

    fn kube_log(&mut self, message: impl Into<String>) {
        self.kube_action_log.push(ActionLogEntry { ts: std::time::SystemTime::now(), message: message.into() });
        self.kube_prune_logs();
    }

    fn kube_prune_logs(&mut self) {
        let keep = std::time::Duration::from_secs(self.kube_log_retention_minutes.max(5) * 60);
        let now = std::time::SystemTime::now();
        self.kube_action_log.retain(|e| now.duration_since(e.ts).unwrap_or_default() <= keep);
        if self.kube_action_log.len() > 2000 {
            let drop = self.kube_action_log.len() - 2000;
            self.kube_action_log.drain(0..drop);
        }
    }

    fn kube_history_limit_clamp(&mut self) {
        if self.kube_history_limit < 10 { self.kube_history_limit = 10; }
        if self.kube_history_limit > 1000 { self.kube_history_limit = 1000; }
        if self.kube_undo.len() > self.kube_history_limit {
            let drop = self.kube_undo.len() - self.kube_history_limit;
            self.kube_undo.drain(0..drop);
        }
    }

    fn has_unsaved_changes(&self) -> bool {
        if self.script_dirty { return true; }
        if self.open_script_tabs.iter().any(|t| t.dirty) { return true; }
        if self.config_dirty { return true; }
        if self.quest_editor_dirty { return true; }
        if self.sdrp_dirty || self.bhmenu_dirty || self.fancymenu_file_dirty { return true; }
        false
    }

    fn kube_find_next(&mut self) {
        let q = self.kube_find_query.clone();
        if q.is_empty() { self.status = "Find: empty query.".into(); return; }
        let hay = self.script_text.clone();
        let start = self.kube_last_find_idx.unwrap_or(0);
        let start = start.min(hay.len());
        let found = hay[start..].find(&q).map(|i| start + i).or_else(|| hay.find(&q));
        if let Some(i) = found {
            self.kube_last_find_idx = Some(i + q.len());
            self.status = format!("Found at char {}.", i);
            // no direct cursor control in this editor; show status only
        } else {
            self.status = "Find: no match.".into();
        }
    }

    fn kube_replace_one(&mut self) {
        let q = self.kube_find_query.clone();
        let r = self.kube_replace_query.clone();
        if q.is_empty() { self.status = "Replace: empty find query.".into(); return; }
        let start = self.kube_last_find_idx.unwrap_or(0).saturating_sub(q.len());
        let hay = self.script_text.clone();
        let found = hay[start..].find(&q).map(|i| start + i).or_else(|| hay.find(&q));
        if let Some(i) = found {
            self.kube_push_undo("Replace one");
            self.script_text.replace_range(i..i+q.len(), &r);
            self.script_dirty = true;
            self.kube_last_find_idx = Some(i + r.len());
            self.kube_sync_snapshot_baseline();
            self.status = "Replaced one match.".into();
        } else {
            self.status = "Replace: no match.".into();
        }
    }

    fn kube_replace_all(&mut self) {
        let q = self.kube_find_query.clone();
        let r = self.kube_replace_query.clone();
        if q.is_empty() { self.status = "Replace all: empty find query.".into(); return; }
        let count = self.script_text.matches(&q).count();
        if count == 0 { self.status = "Replace all: no matches.".into(); return; }
        self.kube_push_undo("Replace all");
        self.script_text = self.script_text.replace(&q, &r);
        self.script_dirty = true;
        self.kube_last_find_idx = None;
        self.kube_sync_snapshot_baseline();
        self.status = format!("Replaced {} match(es).", count);
    }

    fn kube_format_with_prettier(&mut self) {
        let Some(path) = self.selected_script_path() else { self.status = "No script selected to format.".into(); return; };
        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
        if !matches!(ext.as_str(), "js" | "mjs" | "cjs" | "ts" | "json") {
            self.status = "Prettier format: unsupported file type (use .js/.ts/.json).".into();
            return;
        }

        // Try local prettier first, then npx fallback.
        let mut attempts: Vec<(String, Vec<String>)> = Vec::new();
        attempts.push(("npx".into(), vec!["--yes".into(), "prettier".into(), "--stdin-filepath".into(), path.display().to_string()]));
        attempts.push(("prettier".into(), vec!["--stdin-filepath".into(), path.display().to_string()]));

        let mut last_err = String::new();
        for (cmd, args) in attempts {
            let mut c = std::process::Command::new(&cmd);
            c.args(&args)
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped());
            let mut child = match c.spawn() {
                Ok(ch) => ch,
                Err(e) => { last_err = format!("{}: {e}", cmd); continue; }
            };
            if let Some(mut stdin) = child.stdin.take() {
                use std::io::Write;
                if let Err(e) = stdin.write_all(self.script_text.as_bytes()) {
                    last_err = format!("{} stdin: {e}", cmd); let _ = child.kill(); continue;
                }
            }
            let out = match child.wait_with_output() {
                Ok(o) => o,
                Err(e) => { last_err = format!("{} wait: {e}", cmd); continue; }
            };
            if !out.status.success() {
                let stderr = String::from_utf8_lossy(&out.stderr);
                last_err = format!("{} failed: {}", cmd, stderr.lines().next().unwrap_or("unknown error"));
                continue;
            }
            let formatted = String::from_utf8_lossy(&out.stdout).to_string();
            if formatted == self.script_text {
                self.status = "Prettier: already formatted.".into();
                return;
            }
            self.kube_push_undo("Format with Prettier");
            self.script_text = formatted;
            self.script_dirty = true;
            self.kube_sync_snapshot_baseline();
            self.status = "Formatted with Prettier.".into();
            self.kube_log("Formatted script with Prettier");
            return;
        }
        self.status = format!("Prettier format failed: {}", last_err);
    }

    fn save_current_script(&mut self) {
        let Some(path) = self.selected_script_path() else { self.status = "No script selected.".into(); return; };
        match std::fs::write(&path, &self.script_text) {
            Ok(_) => {
                self.script_dirty = false;
                self.kube_sync_active_tab();
                self.status = format!("Saved {}", path.display());
            }
            Err(e) => { self.status = format!("Save failed: {e}"); }
        }
    }

    fn create_new_script(&mut self) {
        let Some(mp) = self.modpack.as_ref() else { self.status = "Load a modpack first.".into(); return; };
        let Some(kube_root) = mp.kubejs.clone() else { self.status = "No kubejs folder found in modpack.".into(); return; };
        let name = self.new_script_name.trim();
        let (dir, default_name, ext, template) = match self.new_script_kind {
            ScriptKind::Server => ("server_scripts", "main.js", "js", SERVER_TEMPLATE),
            ScriptKind::Startup => ("startup_scripts", "main.js", "js", STARTUP_TEMPLATE),
            ScriptKind::Client => ("client_scripts", "main.js", "js", CLIENT_TEMPLATE),
            ScriptKind::Data => ("data/packbench/recipes", "example.json", "json", DATA_TEMPLATE),
            _ => ("server_scripts", "main.js", "js", SERVER_TEMPLATE),
        };
        let mut file_name = if name.is_empty() { default_name.to_string() } else { name.to_string() };
        if !file_name.contains('.') { file_name.push('.'); file_name.push_str(ext); }
        let lname = file_name.to_lowercase();
        let content = if self.new_script_kind == ScriptKind::Startup {
            if lname.contains("block") { STARTUP_BLOCK_TEMPLATE.replace("__NAME__", &file_name) }
            else if lname.contains("fluid") { STARTUP_FLUID_TEMPLATE.replace("__NAME__", &file_name) }
            else if lname.contains("item") { STARTUP_ITEM_TEMPLATE.replace("__NAME__", &file_name) }
            else { STARTUP_TEMPLATE.replace("__NAME__", &file_name) }
        } else if self.new_script_kind == ScriptKind::Data && lname.contains("loot") {
            DATA_LOOT_TEMPLATE.replace("__NAME__", &file_name)
        } else {
            template.replace("__NAME__", &file_name)
        };
        let path = kube_root.join(dir).join(&file_name);
        if let Some(parent) = path.parent() { let _ = std::fs::create_dir_all(parent); }
        if path.exists() { self.status = format!("File already exists: {}", path.display()); return; }
        match std::fs::write(&path, &content) {
            Ok(_) => {
                self.status = format!("Created {}", path.display());
                self.new_script_name.clear();
                self.kube_project = scan_kubejs(&kube_root).ok();
                if let Some(proj) = &self.kube_project {
                    if let Some((i, _)) = proj.scripts.iter().enumerate().find(|(_, s)| s.path == path) {
                        self.selected_script = Some(i);
                        self.script_text = content;
                        self.script_dirty = false;
                        self.kube_last_snapshot_text = self.script_text.clone();
                    }
                }
            }
            Err(e) => self.status = format!("Failed to create file: {e}"),
        }
    }

    fn save_current_quest_file(&mut self) {
        let Some(idx) = self.selected_quest_file else { self.status = "No quest file selected.".into(); return; };
        let Some(qf) = self.quest_files.get(idx) else { return; };
        match save_quest_file(qf) {
            Ok(_) => { self.quest_editor_dirty = false; self.status = format!("Saved {}", qf.path.display()); self.quest_message = "Saved.".into(); }
            Err(e) => { self.status = format!("Save failed: {e:#}"); self.quest_message = format!("Save failed: {e:#}"); }
        }
    }

    fn reload_selected_quest_editor(&mut self) {
        let Some(qf_idx) = self.selected_quest_file else { self.quest_editor_raw.clear(); return; };
        let Some(qf) = self.quest_files.get(qf_idx) else { self.quest_editor_raw.clear(); return; };
        let value: Option<&snbt::SnbtValue> = if qf.kind == QuestFileKind::Chapter {
            if let Some(qidx) = self.selected_quest {
                qf.root.get("quests").and_then(|v| v.as_list()).and_then(|l| l.get(qidx))
            } else {
                Some(&qf.root)
            }
        } else {
            Some(&qf.root)
        };
        let Some(v) = value else { self.quest_editor_raw.clear(); return; };
        self.quest_editor_raw = self.serialize_for_editor(qf.format, v);
        self.quest_editor_dirty = false;
    }

    fn serialize_for_editor(&self, format: crate::quests::model::FileFormat, v: &snbt::SnbtValue) -> String {
        match format {
            crate::quests::model::FileFormat::Snbt => snbt::to_pretty_snbt(v),
            crate::quests::model::FileFormat::Json | crate::quests::model::FileFormat::Json5 => {
                let json = crate::quests::loader::snbt_to_json(v);
                let mut s = serde_json::to_string_pretty(&json).unwrap_or_else(|_| "{}".to_string());
                s.push('\n');
                s
            }
        }
    }

    fn parse_editor_value(&self, format: crate::quests::model::FileFormat, text: &str) -> Result<snbt::SnbtValue> {
        match format {
            crate::quests::model::FileFormat::Snbt => snbt::parse(text),
            crate::quests::model::FileFormat::Json => {
                let v: serde_json::Value = serde_json::from_str(text).context("parse JSON")?;
                Ok(crate::quests::loader::json_to_snbt(v))
            }
            crate::quests::model::FileFormat::Json5 => {
                let v: serde_json::Value = json5::from_str(text).map_err(|e| anyhow::anyhow!("parse JSON5: {e}"))?;
                Ok(crate::quests::loader::json_to_snbt(v))
            }
        }
    }

    fn apply_quest_editor(&mut self) {
        let Some(qf_idx) = self.selected_quest_file else { return; };
        let (format, kind) = {
            let Some(qf) = self.quest_files.get(qf_idx) else { return; };
            (qf.format, qf.kind.clone())
        };
        let parsed = match self.parse_editor_value(format, &self.quest_editor_raw) {
            Ok(v) => v,
            Err(e) => { self.quest_message = format!("Parse error: {e:#}"); return; }
        };
        let Some(qf) = self.quest_files.get_mut(qf_idx) else { return; };
        if kind == QuestFileKind::Chapter {
            if let Some(qidx) = self.selected_quest {
                if let Some(quests) = qf.root.get("quests").cloned() {
                    if let snbt::SnbtValue::List(mut list) = quests {
                        if qidx < list.len() {
                            list[qidx] = parsed;
                            qf.root.set("quests", snbt::SnbtValue::List(list));
                            self.quest_editor_dirty = true;
                            self.quest_message = "Applied edit to quest (not saved to disk yet).".into();
                            return;
                        }
                    }
                }
                self.quest_message = "Could not locate quest in chapter.".into();
            } else {
                qf.root = parsed;
                self.quest_editor_dirty = true;
                self.quest_message = "Applied edit to file (not saved to disk yet).".into();
            }
        } else {
            qf.root = parsed;
            self.quest_editor_dirty = true;
            self.quest_message = "Applied edit to file (not saved to disk yet).".into();
        }
    }

    fn add_new_quest(&mut self) {
        let Some(qf_idx) = self.selected_quest_file else { self.quest_message = "Select a chapter first.".into(); return; };
        let Some(qf) = self.quest_files.get_mut(qf_idx) else { return; };
        if qf.kind != QuestFileKind::Chapter { self.quest_message = "Selected file is not a chapter.".into(); return; }
        let new_id = make_hex_id();
        let new_quest = snbt::parse(&format!(r#"{{
	id: "{new_id}"
	tasks: [{{
		id: "{task_id}"
		type: "checkmark"
	}}]
	title: "New Quest"
	x: 0.0d
	y: 0.0d
}}"#, new_id=new_id, task_id=make_hex_id())).unwrap();
        let mut quests = match qf.root.get("quests").cloned() {
            Some(snbt::SnbtValue::List(l)) => l,
            _ => Vec::new(),
        };
        quests.push(new_quest);
        let new_index = quests.len() - 1;
        qf.root.set("quests", snbt::SnbtValue::List(quests));
        self.selected_quest = Some(new_index);
        self.quest_editor_dirty = true;
        self.reload_selected_quest_editor();
        self.quest_message = format!("Added new quest {new_id}. Remember to save.");
    }

    fn auto_layout_selected_chapter(&mut self) {
        let Some(qf_idx) = self.selected_quest_file else { return; };
        let Some(qf) = self.quest_files.get_mut(qf_idx) else { return; };
        if qf.kind != QuestFileKind::Chapter { self.quest_message = "Not a chapter.".into(); return; }
        let Some(snbt::SnbtValue::List(mut quests)) = qf.root.get("quests").cloned() else { self.quest_message = "No quests.".into(); return; };
        // Simple grid layout preserving order, centered around (0,0)
        let cols = 8usize;
        let spacing = 2.0f64;
        let total = quests.len();
        let rows = ((total as f64) / (cols as f64)).ceil().max(1.0);
        let x_off = ((cols as f64) - 1.0) / 2.0;
        let y_off = (rows - 1.0) / 2.0;
        for (i, q) in quests.iter_mut().enumerate() {
            let row = (i / cols) as f64;
            let col = (i % cols) as f64;
            q.set("x", snbt::SnbtValue::Double((col - x_off) * spacing));
            q.set("y", snbt::SnbtValue::Double((row - y_off) * spacing));
        }
        qf.root.set("quests", snbt::SnbtValue::List(quests));
        self.quest_editor_dirty = true;
        self.reload_selected_quest_editor();
        self.quest_message = "Auto-laid out quests in a centered grid (0,0 center, not saved yet).".into();
    }
}

impl eframe::App for PackBenchApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.apply_theme(ctx);
        self.poll_icon_results(ctx);
        self.ui_sidebar(ctx);
        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.heading(egui::RichText::new("PackBench").strong());
                ui.label(egui::RichText::new("Modpack Workbench").weak());
                ui.separator();
                ui.label("Modpack:");

                // Dropdown of known modpacks (saved + scanned) + current
                let mut options: Vec<(String, String)> = Vec::new(); // (label, path)
                let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
                let mut push_opt = |name: &str, path: &str| {
                    let p = path.trim().to_string();
                    if p.is_empty() { return; }
                    if seen.insert(p.clone()) { options.push((format!("{}  —  {}", name, p), p)); }
                };
                for inst in &self.instance_library.saved { push_opt(&inst.name, &inst.path); }
                for inst in &self.scanned_instances { push_opt(&inst.name, &inst.path); }
                if !self.modpack_path_input.trim().is_empty() {
                    let cur = self.modpack_path_input.trim().to_string();
                    if !seen.contains(&cur) {
                        let label = self.modpack.as_ref().map(|m| m.name()).unwrap_or_else(|| "Current".to_string());
                        options.insert(0, (format!("{}  —  {}", label, cur), cur));
                    }
                }

                let selected_path = self.modpack_path_input.trim().trim_matches('"').to_string();
                let selected_label = options.iter().find(|(_, p)| p == &selected_path)
                    .map(|(l, _)| l.clone())
                    .unwrap_or_else(|| if selected_path.is_empty() { "Select a modpack...".to_string() } else { selected_path.clone() });

                let mut switch_to: Option<String> = None;
                egui::ComboBox::from_id_salt("modpack_select")
                    .selected_text(egui::RichText::new(selected_label).monospace())
                    .width(420.0)
                    .show_ui(ui, |ui| {
                        for (label, path) in &options {
                            let is_sel = path == &selected_path;
                            if ui.selectable_label(is_sel, label).clicked() {
                                switch_to = Some(path.clone());
                            }
                        }
                        if options.is_empty() {
                            ui.label(egui::RichText::new("No saved/scanned modpacks yet. Use Browse... or add folders in Settings.").weak());
                        }
                    });

                if ui.button("Refresh list").clicked() {
                    self.refresh_scanned_instances();
                    self.status = format!("Found {} instance(s).", self.scanned_instances.len());
                }

                if let Some(path) = switch_to {
                    if path != selected_path {
                        if self.has_unsaved_changes() {
                            self.status = "Unsaved changes — save before switching modpacks.".into();
                        } else {
                            self.modpack_path_input = path.clone();
                            match self.load_modpack(&PathBuf::from(path)) {
                                Ok(_) => {}
                                Err(e) => self.status = format!("Failed to load: {e:#}"),
                            }
                        }
                    }
                }

                if ui.button("Browse...").clicked() {
                    if self.has_unsaved_changes() {
                        self.status = "Unsaved changes — save before switching modpacks.".into();
                    } else {
                        self.pick_modpack_folder();
                    }
                }
                if ui.button("Reload").clicked() {
                    let p = PathBuf::from(self.modpack_path_input.trim().trim_matches('"'));
                    if p.as_os_str().is_empty() {
                        self.status = "No modpack selected.".into();
                    } else {
                        match self.load_modpack(&p) {
                            Ok(_) => {}
                            Err(e) => self.status = format!("Failed to load: {e:#}"),
                        }
                    }
                }
                if ui.button("Save path").clicked() {
                    self.save_current_as_instance();
                }
                ui.separator();
                let mut resume = self.app_state.resume_last_project;
                if ui.checkbox(&mut resume, "Resume last project on launch").changed() {
                    self.app_state.resume_last_project = resume;
                    let _ = self.app_state.save();
                }
                let mut remember_tab = self.app_state.remember_last_tab;
                if ui.checkbox(&mut remember_tab, "Remember last tab").changed() {
                    self.app_state.remember_last_tab = remember_tab;
                    let _ = self.app_state.save();
                }
                ui.separator();
                let theme_label = match self.theme { ThemeMode::Dark => "Theme: Dark", ThemeMode::Light => "Theme: Light" };
                if ui.button(theme_label).clicked() {
                    self.theme = match self.theme { ThemeMode::Dark => ThemeMode::Light, ThemeMode::Light => ThemeMode::Dark };
                }
            });
        });

        if let Some(pending) = self.pending_delete_path.clone() {
            let mut do_delete = false;
            let mut cancel = false;
            egui::Window::new("Confirm delete")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label("Delete this item?");
                    ui.add_space(6.0);
                    ui.monospace(pending.display().to_string());
                    ui.add_space(8.0);
                    let is_dir = pending.is_dir();
                    if is_dir {
                        ui.colored_label(egui::Color32::from_rgb(255, 180, 120), "This is a folder. All contents will be deleted.");
                        ui.add_space(6.0);
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Cancel").clicked() { cancel = true; }
                        let del_btn = egui::Button::new(egui::RichText::new("Delete").color(egui::Color32::WHITE)).fill(egui::Color32::from_rgb(170, 60, 60));
                        if ui.add(del_btn).clicked() { do_delete = true; }
                    });
                });
            if cancel { self.pending_delete_path = None; }
            if do_delete {
                let path = pending.clone();
                let ok = if path.is_dir() { std::fs::remove_dir_all(&path).is_ok() } else { std::fs::remove_file(&path).is_ok() };
                if ok {
                    self.status = format!("Deleted: {}", path.display());
                    // config selection cleanup
                    let was_selected_cfg = self.selected_config.and_then(|i| self.config_project.files.get(i)).map(|f| f.path == path || f.path.starts_with(&path)).unwrap_or(false);
                    if was_selected_cfg { self.selected_config = None; self.config_text.clear(); self.config_dirty = false; }
                    // kube selection cleanup
                    if let Some(sel) = self.selected_script {
                        if let Some(s) = self.kube_project.as_ref().and_then(|p| p.scripts.get(sel)) {
                            if s.path == path || s.path.starts_with(&path) {
                                self.selected_script = None; self.script_text.clear(); self.script_dirty = false;
                            }
                        }
                    }
                    self.refresh_config_project();
                    if let Some(root) = self.kube_project.as_ref().map(|p| p.root.clone()) {
                        self.kube_project = scan_kubejs(&root).ok();
                    }
                } else {
                    self.status = format!("Failed to delete: {}", path.display());
                }
                self.pending_delete_path = None;
            }
        }

        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(&self.status);
                if self.is_loading_modpack {
                    ui.add(egui::Spinner::new());
                    ui.label(egui::RichText::new("Loading...").small());
                }
                if self.icon_loading_total > 0 && self.icon_loading_done < self.icon_loading_total {
                    let done = self.icon_loading_done;
                    let total = self.icon_loading_total;
                    ui.add(egui::ProgressBar::new(done as f32 / total as f32).text(format!("Icons {}/{}", done, total)).desired_width(180.0));
                }
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            let prev_tab = self.tab;
            match self.tab {
                Tab::Dashboard => self.ui_dashboard(ui),
                Tab::KubeJs => self.ui_kubejs(ui),
                Tab::Configs => self.ui_configs(ui),
                Tab::Quests => self.ui_quests(ui),
                Tab::Mods => self.ui_mods(ui),
                Tab::Items => self.ui_items(ui),
                Tab::PackTools => self.ui_pack_tools(ui),
                Tab::Database => self.ui_database(ui),
                Tab::CrashLogs => self.ui_crash_logs(ui),
                Tab::Settings => self.ui_settings(ui),
            }
            if self.tab != prev_tab {
                self.save_current_tab_state();
            }
        });
    }
}

impl PackBenchApp {
    fn apply_theme(&self, ctx: &egui::Context) {
        let mut visuals = match self.theme {
            ThemeMode::Dark => egui::Visuals::dark(),
            ThemeMode::Light => egui::Visuals::light(),
        };
        // PackBench accent (emerald/teal) + readable contrast
        let accent = egui::Color32::from_rgb(72, 199, 142);
        let accent_soft = egui::Color32::from_rgb(46, 140, 102);
        visuals.selection.bg_fill = accent_soft;
        visuals.selection.stroke.color = accent;
        visuals.hyperlink_color = accent;
        visuals.widgets.hovered.bg_stroke.color = accent;
        visuals.widgets.active.bg_stroke.color = accent;
        visuals.widgets.active.fg_stroke.color = egui::Color32::WHITE;
        if matches!(self.theme, ThemeMode::Dark) {
            visuals.extreme_bg_color = egui::Color32::from_rgb(18, 22, 28);
            visuals.panel_fill = egui::Color32::from_rgb(24, 29, 36);
            visuals.window_fill = egui::Color32::from_rgb(28, 34, 42);
            visuals.faint_bg_color = egui::Color32::from_rgb(34, 41, 50);
        }
        ctx.set_visuals(visuals);
    }

    fn ui_settings(&mut self, ui: &mut egui::Ui) {
        ui.heading("Settings");
        ui.small("App behavior, editor, LSP, and storage. Changes save automatically where noted.");
        ui.add_space(8.0);

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.columns(2, |cols| {
                // LEFT COLUMN
                cols[0].group(|ui| {
                    ui.label(egui::RichText::new("Behavior").strong());
                    ui.add_space(4.0);
                    let mut resume = self.app_state.resume_last_project;
                    if ui.checkbox(&mut resume, "Resume last project on launch").changed() {
                        self.app_state.resume_last_project = resume;
                        let _ = self.app_state.save();
                    }
                    let mut remember_tab = self.app_state.remember_last_tab;
                    if ui.checkbox(&mut remember_tab, "Remember last tab on launch").changed() {
                        self.app_state.remember_last_tab = remember_tab;
                        if remember_tab {
                            self.app_state.last_tab = serde_json::to_value(self.tab).ok().and_then(|v| v.as_str().map(|s| s.to_string())).unwrap_or_else(|| "dashboard".to_string());
                        }
                        let _ = self.app_state.save();
                    }
                    let mut sidebar_hover = self.app_state.sidebar_hover_popout;
                    if ui.checkbox(&mut sidebar_hover, "Sidebar hover popout").changed() {
                        self.app_state.sidebar_hover_popout = sidebar_hover;
                        let _ = self.app_state.save();
                    }
                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new("Editor").strong());
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label("Open tabs limit:");
                        let mut limit = self.kube_max_open_tabs as i64;
                        if ui.add(egui::DragValue::new(&mut limit).range(1..=40).speed(1)).changed() {
                            self.kube_max_open_tabs = limit.clamp(1, 40) as usize;
                        }
                    });
                    ui.checkbox(&mut self.kube_zebra_stripes, "Brighten every other line (subtle)");
                    ui.checkbox(&mut self.kube_auto_indent, "Auto-indent (basic)");
                    ui.small("Zebra stripes are low-opacity to avoid fighting syntax colors.");
                    ui.add_space(6.0);
                    ui.label("External editor command:");
                    let resp = ui.add(egui::TextEdit::singleline(&mut self.app_state.external_editor_command).desired_width(f32::INFINITY).hint_text("code --goto {path}  /  zed {path}  /  kate {path}"));
                    if resp.changed() { let _ = self.app_state.save(); }
                    ui.small("Used by right-click > Open in external editor. {path} is replaced with the file path (appended if omitted).");
                });

                cols[0].add_space(8.0);
                cols[0].group(|ui| {
                    ui.label(egui::RichText::new("LSP (JavaScript / TypeScript)").strong());
                    ui.small("Local stdio language server (no remote host).");
                    ui.add_space(4.0);
                    ui.checkbox(&mut self.lsp_enabled, "Enable LSP (auto-start when available)");
                    ui.horizontal(|ui| {
                        ui.label("Command:");
                        ui.add(egui::TextEdit::singleline(&mut self.lsp_command).desired_width(f32::INFINITY));
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Start / Restart LSP").clicked() { self.lsp_start(); }
                        if ui.button("Stop LSP").clicked() { self.lsp_stop(); }
                    });
                    ui.small(format!("Status: {}", self.lsp_status));
                    ui.small("Recommended: `typescript-language-server --stdio` (Node/npm required).");
                });

                cols[0].add_space(8.0);
                cols[0].group(|ui| {
                    ui.label(egui::RichText::new("Storage / Database").strong());
                    ui.small("Mod scan cache is local SQLite. Empty scans are skipped.");
                    ui.small("Remote SQL servers not supported yet; point the DB path to a synced/mounted folder if needed.");
                    ui.add_space(4.0);
                    let db_path = self.mod_scan_db.as_ref().map(|d| d.path.display().to_string()).unwrap_or_else(|| "(unavailable)".to_string());
                    ui.label(egui::RichText::new(format!("Current DB: {}", db_path)).small());
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.app_state.mod_db_path).desired_width(f32::INFINITY).hint_text("Empty = default local SQLite DB"));
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Apply / Reopen").clicked() {
                            let p = self.app_state.mod_db_path.trim().to_string();
                            let res = if p.is_empty() { ModCacheDb::open_default() } else { ModCacheDb::open_path(std::path::PathBuf::from(&p)) };
                            match res {
                                Ok(db) => { self.mod_scan_db = Some(db); let _ = self.app_state.save(); self.db_status = "Database opened.".into(); self.refresh_db_view(); }
                                Err(e) => { self.db_status = format!("Failed to open DB: {e:#}"); }
                            }
                        }
                        if ui.button("Use default").clicked() {
                            self.app_state.mod_db_path.clear();
                            match ModCacheDb::open_default() {
                                Ok(db) => { self.mod_scan_db = Some(db); let _ = self.app_state.save(); self.db_status = "Using default database.".into(); self.refresh_db_view(); }
                                Err(e) => self.db_status = format!("Failed to open default DB: {e:#}"),
                            }
                        }
                    });
                    if !self.db_status.is_empty() { ui.small(&self.db_status); }
                });

                // RIGHT COLUMN
                cols[1].group(|ui| {
                    ui.label(egui::RichText::new("Instance folders").strong());
                    ui.small("Bind launcher folders so modpacks appear in the top dropdown and Dashboard.");
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.new_folder_input).desired_width(f32::INFINITY).hint_text("Folder that contains instance folders"));
                    });
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Add folder").clicked() { self.add_folder_from_input(); }
                        if ui.button("Browse + add").clicked() { self.pick_and_add_folder(); }
                        if ui.button("Rescan").clicked() {
                            self.refresh_scanned_instances();
                            self.status = format!("Scanned {} folder(s), found {} instance(s).", self.instance_library.folders.len(), self.scanned_instances.len());
                        }
                    });
                    ui.small(format!("Library: {}", instances::config_location_label()));
                    ui.small(format!("State: {}", instances::state_location_label()));
                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new("Detected launcher defaults").strong());
                    ui.small("Add common locations (only existing paths are useful).");
                    let defaults = instances::default_instance_folders();
                    let mut add_one: Option<String> = None;
                    let mut add_all = false;
                    ui.horizontal(|ui| {
                        if ui.button("Add all detected").clicked() { add_all = true; }
                    });
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical().id_salt("settings_defaults_scroll").max_height(260.0).show(ui, |ui| {
                        for d in &defaults {
                            let already = self.instance_library.folders.iter().any(|f| f == &d.path);
                            ui.horizontal_wrapped(|ui| {
                                let status = if d.exists { "found" } else { "missing" };
                                let label = format!("[{}] {} — {}", d.launcher, status, d.path);
                                if already {
                                    ui.add_enabled(false, egui::Button::new("Added"));
                                } else if d.exists && ui.button("Add").clicked() {
                                    add_one = Some(d.path.clone());
                                } else if !d.exists {
                                    ui.add_enabled(false, egui::Button::new("Add"));
                                }
                                if d.exists { ui.small(label); } else { ui.small(egui::RichText::new(label).weak()); }
                            });
                        }
                    });
                    if add_all {
                        let mut added = 0usize;
                        let mut found = 0usize;
                        for d in defaults.iter().filter(|d| d.exists) {
                            found += 1;
                            if self.instance_library.add_folder(d.path.clone()) { added += 1; }
                        }
                        self.refresh_scanned_instances();
                        self.persist_instance_library();
                        self.status = format!("Added {} default folder(s) ({} detected).", added, found);
                    } else if let Some(path) = add_one {
                        let existed = instances::scan_folder(&path).len();
                        let added = self.instance_library.add_folder(path.clone());
                        self.refresh_scanned_instances();
                        self.persist_instance_library();
                        self.status = if added {
                            format!("Added folder ({} instance(s) found): {}", existed, path)
                        } else {
                            format!("Folder already saved ({} instance(s) found): {}", existed, path)
                        };
                    }
                });

                cols[1].add_space(8.0);
                cols[1].group(|ui| {
                    ui.label(egui::RichText::new("Formatting (Prettier)").strong());
                    ui.small("Local CLI only (no hosted server). Tries `npx --yes prettier ...`, then `prettier ...`.");
                    ui.small("Use the Format button in the KubeJS editor for .js/.ts/.json files.");
                });

                cols[1].add_space(8.0);
                cols[1].group(|ui| {
                    ui.label(egui::RichText::new("Keybinds (editor)").strong());
                    ui.small("VS Code-style shortcuts. Edit to rebind (format: Ctrl+Shift+K, Alt+Up, Tab). Saved automatically.");
                    ui.add_space(4.0);
                    let mut changed = false;
                    egui::Grid::new("keybinds_grid").striped(true).min_col_width(120.0).show(ui, |ui| {
                        ui.strong("Action"); ui.strong("Key"); ui.end_row();
                        let kb = &mut self.app_state.keybinds;
                        let rows: Vec<(&str, &mut String)> = vec![
                            ("Save file", &mut kb.save),
                            ("Find", &mut kb.find),
                            ("Replace", &mut kb.replace),
                            ("Undo", &mut kb.undo),
                            ("Redo", &mut kb.redo),
                            ("Toggle line comment", &mut kb.toggle_comment),
                            ("Indent selection/line", &mut kb.indent),
                            ("Outdent selection/line", &mut kb.outdent),
                            ("Move line up", &mut kb.move_line_up),
                            ("Move line down", &mut kb.move_line_down),
                            ("Duplicate line/selection down", &mut kb.duplicate_line_down),
                            ("Duplicate line/selection up", &mut kb.duplicate_line_up),
                            ("Delete line(s)", &mut kb.delete_line),
                            ("Select line", &mut kb.select_line),
                            ("Insert line below", &mut kb.insert_line_below),
                            ("Insert line above", &mut kb.insert_line_above),
                            ("Go to line (placeholder)", &mut kb.go_to_line),
                            ("Focus file filter (placeholder)", &mut kb.focus_file_filter),
                            ("Format (Prettier)", &mut kb.format),
                            ("Close tab", &mut kb.close_tab),
                        ];
                        for (label, val) in rows {
                            ui.label(label);
                            if ui.add(egui::TextEdit::singleline(val).desired_width(140.0)).changed() { changed = true; }
                            ui.end_row();
                        }
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Reset keybinds to defaults").clicked() {
                            self.app_state.keybinds = crate::instances::EditorKeybinds::default();
                            changed = true;
                        }
                    });
                    if changed { let _ = self.app_state.save(); }
                    ui.add_space(4.0);
                    ui.small("Notes: comment toggle uses // for JS/TS/JSON-ish and # for TOML/YAML/properties-style configs. Ctrl+D multi-cursor is not supported by the current editor widget.");
                });
            });
        });
    }

    fn ui_dashboard(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.heading("Modpack Workspace");
        });
        ui.add_space(8.0);
        if self.ui.dashboard_summary {
        let mp_summary = self.modpack.as_ref().map(|mp| mp.summary());
        let kube_script_count = self.kube_project.as_ref().map(|p| p.scripts.len()).unwrap_or(0);
        let chapter_count = self.quest_files.iter().filter(|f| f.kind == QuestFileKind::Chapter).count();
        let quest_count: usize = self.quest_files.iter().map(|f| f.quest_count()).sum();
        let mod_record_count = self.mod_index.mods.len();
        let jar_count = self.jar_mods.len();
        let item_count: usize = self.mod_index.items_by_mod.values().map(|s| s.len()).sum();
        let ns_count = self.mod_index.items_by_mod.len();

        if mp_summary.is_some() {
            let loader = match (&self.modpack.as_ref().and_then(|m| m.loader_name.clone()), &self.modpack.as_ref().and_then(|m| m.loader_version.clone())) {
                (Some(n), Some(v)) => format!("{} {}", n, v),
                (Some(n), None) => n.clone(),
                (None, Some(v)) => v.clone(),
                (None, None) => "Unknown".to_string(),
            };
            let mc_ver = self.modpack.as_ref().and_then(|m| m.minecraft_version.clone()).unwrap_or_else(|| "Unknown".to_string());
            let mp_name = self.modpack.as_ref().map(|m| m.name()).unwrap_or_else(|| "Unknown".to_string());
            let mp_root = self.modpack.as_ref().map(|m| m.root.display().to_string()).unwrap_or_default();

            ui.group(|ui| {
                ui.set_min_width(ui.available_width());
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(mp_name).strong().size(16.0));
                    ui.small(&mp_root);
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new("MC").weak()); ui.monospace(&mc_ver); ui.separator();
                        ui.label(egui::RichText::new("Loader").weak()); ui.monospace(&loader); ui.separator();
                        ui.label(egui::RichText::new("Mods").weak()); ui.monospace(format!("{}", self.jar_mods.len())); ui.separator();
                        ui.label(egui::RichText::new("KubeJS files").weak()); ui.monospace(format!("{}", kube_script_count)); ui.separator();
                        ui.label(egui::RichText::new("Chapters").weak()); ui.monospace(format!("{}", chapter_count)); ui.separator();
                        ui.label(egui::RichText::new("Quests").weak()); ui.monospace(format!("{}", quest_count)); ui.separator();
                        ui.label(egui::RichText::new("Item IDs").weak()); ui.monospace(format!("{}", item_count)); ui.separator();
                        ui.label(egui::RichText::new("Namespaces").weak()); ui.monospace(format!("{}", ns_count)); ui.separator();
                        ui.label(egui::RichText::new("Mod records").weak()); ui.monospace(format!("{}", mod_record_count));
                    });
                });
            });

            ui.add_space(10.0);
        } else {
            ui.label("No modpack loaded.");
            ui.label("Use the path box above, or pick a saved instance below.");
            ui.add_space(8.0);
        }
        }

        if self.ui.dashboard_instances {
        ui.horizontal_wrapped(|ui| {
            ui.heading("Instances");
            ui.small("Saved instances and scanned folders. Manage paths/folder settings in the Settings tab.");
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if ui.button("Open Settings (paths/folders)").clicked() { self.tab = Tab::Settings; self.save_current_tab_state(); }
            if ui.button("Rescan folders").clicked() {
                self.refresh_scanned_instances();
                self.status = format!("Scanned {} folder(s), found {} instance(s).", self.instance_library.folders.len(), self.scanned_instances.len());
            }
        });

        ui.add_space(8.0);
        let panel_h = ((ui.available_height() - 24.0) * 0.42).clamp(180.0, 360.0);
        let total_w = ui.available_width().max(400.0);
        let left_w = (total_w * 0.5).clamp(220.0, total_w - 220.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(egui::vec2(left_w, panel_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    ui.label(egui::RichText::new("Saved instances").strong());
                    ui.small("Pinned instances for one-click open.");
                    ui.separator();
                    if self.instance_library.saved.is_empty() {
                        ui.label(egui::RichText::new("No saved instances yet.").weak());
                    } else {
                        let mut open_path: Option<String> = None;
                        let mut remove_path: Option<String> = None;
                        egui::ScrollArea::both().id_salt("saved_instances").auto_shrink([false, false]).show(ui, |ui| {
                            for inst in &self.instance_library.saved {
                                ui.horizontal(|ui| {
                                    ui_instance_icon(ui, inst.icon_path.as_deref(), 22.0);
                                    let label = format!("{}  —  {}", inst.name, inst.path);
                                    if ui.button("Open").clicked() { open_path = Some(inst.path.clone()); }
                                    if ui.small_button("Remove").clicked() { remove_path = Some(inst.path.clone()); }
                                    ui.label(label);
                                });
                            }
                        });
                        if let Some(p) = open_path { self.open_instance_path(&p); }
                        if let Some(p) = remove_path {
                            self.instance_library.remove_saved(&p);
                            self.persist_instance_library();
                            self.status = "Removed saved instance.".into();
                        }
                    }
                });
            });
            ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), panel_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    ui.label(egui::RichText::new("Instance folders").strong());
                    ui.small("Folders scanned for instances (bind a whole launcher folder).");
                    ui.separator();
                    if self.instance_library.folders.is_empty() {
                        ui.label(egui::RichText::new("No folders bound yet.").weak());
                    } else {
                        let mut remove_folder: Option<String> = None;
                        egui::ScrollArea::both().id_salt("instance_folders").auto_shrink([false, false]).show(ui, |ui| {
                            for folder in &self.instance_library.folders.clone() {
                                ui.horizontal(|ui| {
                                    if ui.small_button("Remove").clicked() { remove_folder = Some(folder.clone()); }
                                    ui.label(folder);
                                });
                            }
                        });
                        if let Some(f) = remove_folder {
                            self.instance_library.remove_folder(&f);
                            self.refresh_scanned_instances();
                            self.persist_instance_library();
                            self.status = "Removed folder.".into();
                        }
                    }
                });
            });
        });

        if self.ui.dashboard_scanned {
        ui.add_space(8.0);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("Instances found in bound folders").strong());
                ui.small(format!("({})", self.scanned_instances.len()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut grid = self.app_state.dashboard_instances_grid;
                    if ui.selectable_label(!grid, "Rows").clicked() { grid = false; }
                    if ui.selectable_label(grid, "Grid").clicked() { grid = true; }
                    if grid != self.app_state.dashboard_instances_grid {
                        self.app_state.dashboard_instances_grid = grid;
                        let _ = self.app_state.save();
                    }
                    ui.label("Layout:");
                });
            });
            ui.small("Click Open to load. Click Pin to also save it as a named instance.");
            ui.separator();
            if self.scanned_instances.is_empty() {
                ui.label(egui::RichText::new("No instances found. Add a folder that contains instance subfolders.").weak());
            } else {
                let mut open_path: Option<String> = None;
                let mut pin_inst: Option<SavedInstance> = None;
                let remaining_h = ui.available_height().max(220.0);
                egui::ScrollArea::vertical().id_salt("scanned_instances").auto_shrink([false, false]).min_scrolled_height(remaining_h).show(ui, |ui| {
                    if self.app_state.dashboard_instances_grid {
                        let card_w = 300.0_f32;
                        let avail = ui.available_width().max(card_w);
                        let cols = ((avail / (card_w + 10.0)).floor() as usize).max(1);
                        egui::Grid::new("scanned_instances_grid").num_columns(cols).spacing([10.0, 10.0]).min_col_width(card_w).show(ui, |ui| {
                            for (i, inst) in self.scanned_instances.iter().enumerate() {
                                ui.group(|ui| {
                                    ui.set_min_width(card_w);
                                    ui.set_max_width(card_w);
                                    ui.vertical(|ui| {
                                        ui.horizontal(|ui| {
                                            ui_instance_icon(ui, inst.icon_path.as_deref(), 28.0);
                                            ui.vertical(|ui| {
                                                ui.label(egui::RichText::new(&inst.name).strong());
                                                ui.small(&inst.path);
                                            });
                                        });
                                        ui.add_space(4.0);
                                        ui.horizontal(|ui| {
                                            if ui.button("Open").clicked() { open_path = Some(inst.path.clone()); }
                                            if ui.small_button("Pin").clicked() { pin_inst = Some(inst.clone()); }
                                        });
                                    });
                                });
                                if (i + 1) % cols == 0 { ui.end_row(); }
                            }
                        });
                    } else {
                        egui::ScrollArea::horizontal().id_salt("scanned_instances_rows_h").auto_shrink([false, false]).show(ui, |ui| {
                            ui.vertical(|ui| {
                                for inst in &self.scanned_instances {
                                    ui.horizontal(|ui| {
                                        ui_instance_icon(ui, inst.icon_path.as_deref(), 22.0);
                                        if ui.button("Open").clicked() { open_path = Some(inst.path.clone()); }
                                        if ui.small_button("Pin").clicked() { pin_inst = Some(inst.clone()); }
                                        ui.label(format!("{}  —  {}", inst.name, inst.path));
                                    });
                                }
                            });
                        });
                    }
                });
                if let Some(p) = open_path { self.open_instance_path(&p); }
                if let Some(inst) = pin_inst {
                    let added = self.instance_library.add_saved(inst.name.clone(), inst.path.clone());
                    self.persist_instance_library();
                    self.status = if added { format!("Saved instance: {}", inst.name) } else { format!("Instance already saved: {}", inst.name) };
                }
            }
        });

        }
        } // dashboard_instances
        }); // dashboard ScrollArea
    }

    fn refresh_probejs_ids(&mut self, force: bool) {
        // ProbeJS dump: kubejs/probe/generated/globals.d.ts (contains type Item/Block/Fluid unions)
        let mut roots: Vec<PathBuf> = Vec::new();
        if let Some(mp) = &self.modpack {
            roots.push(mp.root.clone());
            roots.push(mp.minecraft.clone());
        } else {
            let raw = self.modpack_path_input.trim().trim_matches('"').to_string();
            if !raw.is_empty() { roots.push(PathBuf::from(raw)); }
        }
        // Also check common CurseForge instance path hint not required; roots cover loaded instance.
        let mut probe_file: Option<PathBuf> = None;
        for root in &roots {
            let cand = root.join("kubejs").join("probe").join("generated").join("globals.d.ts");
            if cand.is_file() { probe_file = Some(cand); break; }
            // some layouts keep kubejs under minecraft/
            let cand2 = root.join("minecraft").join("kubejs").join("probe").join("generated").join("globals.d.ts");
            if cand2.is_file() { probe_file = Some(cand2); break; }
        }
        let Some(path) = probe_file else {
            // Keep previous IDs if we already had them; just record no-path.
            if force { self.status = "ProbeJS globals.d.ts not found (expected kubejs/probe/generated/globals.d.ts).".into(); }
            return;
        };

        let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if !force {
            if self.probejs_scan_path.as_ref() == Some(&path) {
                // rescan at most every 10s, and only if file changed or never scanned
                let recent = self.probejs_last_scan.map(|t| t.elapsed() < std::time::Duration::from_secs(10)).unwrap_or(false);
                if recent { return; }
            }
        }

        // Parse type unions for Item/Block/Fluid. File is big; scan line-by-line.
        let file = match std::fs::File::open(&path) {
            Ok(f) => f,
            Err(e) => { if force { self.status = format!("Failed to read ProbeJS dump: {e}"); } return; }
        };
        use std::io::BufRead;
        let reader = std::io::BufReader::new(file);
        let mut ids: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        let mut wanted: Option<&'static str> = None;
        let mut buf = String::new();
        let mut in_union = false;
        for line in reader.lines().flatten() {
            let trimmed = line.trim_start();
            if !in_union {
                if trimmed.starts_with("type Item ") { wanted = Some("item"); in_union = true; buf.clear(); buf.push_str(trimmed); }
                else if trimmed.starts_with("type Block ") { wanted = Some("block"); in_union = true; buf.clear(); buf.push_str(trimmed); }
                else if trimmed.starts_with("type Fluid ") { wanted = Some("fluid"); in_union = true; buf.clear(); buf.push_str(trimmed); }
                else { continue; }
            } else {
                buf.push_str(trimmed);
            }

            // Extract quoted ids from current buffer chunk.
            let mut i = 0usize;
            let bytes = buf.as_bytes();
            while i < bytes.len() {
                if bytes[i] == b'"' {
                    if let Some(rel_end) = buf[i+1..].find('"') {
                        let end = i + 1 + rel_end;
                        let id = &buf[i+1..end];
                        // keep namespaced ids only
                        if id.contains(':') && !id.contains(' ') {
                            // skip obviously non-registry recipe-like ids in Item type? Item/Block/Fluid unions are registry ids.
                            ids.insert(id.to_string());
                        }
                        i = end + 1;
                        continue;
                    } else {
                        // unmatched quote; keep tail
                        buf = buf[i..].to_string();
                        // continue reading lines
                        break;
                    }
                }
                i += 1;
            }
            if !buf.is_empty() && !buf.ends_with('"') {
                // if no dangling quote, clear buffer to avoid growth; but dangling quote case handled above
                if !buf.contains('"') { buf.clear(); }
            }

            if in_union && trimmed.ends_with(';') {
                in_union = false;
                wanted = None;
                buf.clear();
            }
        }

        self.probejs_ids = ids.into_iter().collect();
        self.probejs_last_scan = Some(std::time::Instant::now());
        self.probejs_scan_path = Some(path.clone());
        if force || self.status.is_empty() {
            self.status = format!("ProbeJS: loaded {} ids from {}", self.probejs_ids.len(), path.display());
        }
    }

    fn refresh_crash_logs(&mut self) {
        let previously_selected = self.selected_crash_log.and_then(|i| self.crash_logs.get(i).cloned());
        self.crash_logs.clear();
        let mut roots: Vec<PathBuf> = Vec::new();
        if let Some(mp) = &self.modpack {
            roots.push(mp.minecraft.clone());
            roots.push(mp.root.clone());
        } else {
            let raw = self.modpack_path_input.trim().trim_matches('"').to_string();
            if !raw.is_empty() { roots.push(PathBuf::from(raw)); }
        }
        let mut seen = std::collections::BTreeSet::new();
        for root in roots {
            let candidates = [root.join("crash-reports"), root.join("logs"), root.clone()];
            for dir in candidates {
                if let Ok(rd) = std::fs::read_dir(&dir) {
                    for e in rd.flatten() {
                        let p = e.path();
                        if !p.is_file() { continue; }
                        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
                        let is_log = name.ends_with(".log") || name.ends_with(".txt");
                        let looks_crashy = name.contains("crash") || name.contains("latest") || name.contains("debug") || name.contains("kubejs");
                        if is_log && (looks_crashy || dir.file_name().and_then(|s| s.to_str()).unwrap_or("").contains("crash")) {
                            let key = p.to_string_lossy().to_string();
                            if seen.insert(key) { self.crash_logs.push(p); }
                        }
                    }
                }
            }
        }
        self.crash_logs.sort_by(|a, b| {
            let ma = std::fs::metadata(a).and_then(|m| m.modified()).ok();
            let mb = std::fs::metadata(b).and_then(|m| m.modified()).ok();
            mb.cmp(&ma).then_with(|| a.cmp(b))
        });

        // Preserve selection if possible.
        if let Some(prev) = previously_selected {
            if let Some((i, _)) = self.crash_logs.iter().enumerate().find(|(_, p)| *p == &prev) {
                self.selected_crash_log = Some(i);
            } else if !self.crash_logs.is_empty() {
                self.selected_crash_log = Some(0);
                self.load_selected_crash_log();
            } else {
                self.selected_crash_log = None;
                self.crash_log_text.clear();
            }
        } else if !self.crash_logs.is_empty() {
            self.selected_crash_log = Some(0);
            self.load_selected_crash_log();
        } else {
            self.selected_crash_log = None;
            self.crash_log_text.clear();
        }

        // Reload selected log content (keeps view up to date for active log files).
        if self.selected_crash_log.is_some() {
            self.load_selected_crash_log();
        }

        self.crash_logs_last_refresh = Some(std::time::Instant::now());
        self.status = format!("Found {} log file(s).", self.crash_logs.len());
    }

    fn load_selected_crash_log(&mut self) {
        self.crash_log_text.clear();
        let Some(idx) = self.selected_crash_log else { return; };
        let Some(path) = self.crash_logs.get(idx).cloned() else { return; };
        match std::fs::read_to_string(&path) {
            Ok(mut text) => {
                const MAX: usize = 400_000;
                if text.len() > MAX {
                    let tail = text.split_off(text.len().saturating_sub(MAX));
                    text = format!("[truncated to last {} bytes]\\n{}", MAX, tail);
                }
                self.crash_log_text = text;
            }
            Err(e) => {
                self.crash_log_text = format!("Failed to read {}: {e}", path.display());
            }
        }
    }

    fn ui_crash_logs(&mut self, ui: &mut egui::Ui) {
        // Auto-refresh logs/folder scan periodically while tab is open.
        let should_refresh = self.crash_logs_auto_refresh && self.crash_logs_last_refresh
            .map(|t| t.elapsed() > std::time::Duration::from_secs(2))
            .unwrap_or(true);
        if should_refresh {
            self.refresh_crash_logs();
        }

        ui.horizontal_wrapped(|ui| {
            ui.heading("Logs");
            if ui.button("Refresh now").clicked() { self.refresh_crash_logs(); }
            let mut auto = self.crash_logs_auto_refresh;
            if ui.checkbox(&mut auto, "Auto-refresh folder scan").changed() {
                self.crash_logs_auto_refresh = auto;
                if auto { self.refresh_crash_logs(); }
            }
            let mut tail = self.crash_logs_tail;
            if ui.checkbox(&mut tail, "Tail / follow").changed() {
                self.crash_logs_tail = tail;
                if tail { self.crash_logs_auto_refresh = true; self.refresh_crash_logs(); }
            }
            if self.crash_logs_tail {
                ui.small(egui::RichText::new("following (auto-scroll)").weak());
            } else {
                ui.small(egui::RichText::new("auto-refresh scans for new files").weak());
            }
            if let Some(idx) = self.selected_crash_log {
                if let Some(p) = self.crash_logs.get(idx) {
                    if ui.button("Open file location").clicked() { open_file_location(p); }
                    if ui.button("Copy path").clicked() { ui.ctx().copy_text(p.display().to_string()); self.status = "Copied log path.".into(); }
                }
            }
        });
        ui.small("Scans crash-reports/ and logs/ in the loaded instance. Select text in the log, then use Search selection online.");
        ui.add_space(6.0);

        let mut refresh = false;
        let mut open_idx: Option<usize> = None;
        egui::SidePanel::left("crash_logs_list").resizable(true).default_width(320.0).width_range(180.0..=700.0).show_inside(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Filter:");
                ui.text_edit_singleline(&mut self.crash_log_filter);
            });
            if self.crash_logs.is_empty() {
                ui.add_space(8.0);
                ui.label(egui::RichText::new("No logs loaded. Click Refresh.").weak());
            }
            egui::ScrollArea::vertical().auto_shrink([false,false]).show(ui, |ui| {
                let filter = self.crash_log_filter.to_lowercase();
                let mut groups: std::collections::BTreeMap<String, Vec<(usize, String)>> = std::collections::BTreeMap::new();
                for (i, pth) in self.crash_logs.iter().enumerate() {
                    let name = pth.file_name().and_then(|s| s.to_str()).unwrap_or("(file)").to_string();
                    let rel = pth.parent().and_then(|pp| pp.file_name()).and_then(|s| s.to_str()).unwrap_or("(root)").to_string();
                    let label = format!("{}/{}", rel, name);
                    if !filter.is_empty() && !label.to_lowercase().contains(&filter) && !name.to_lowercase().contains(&filter) { continue; }
                    groups.entry(rel).or_default().push((i, name));
                }
                for (group, items) in groups {
                    let header = format!("📁 {} ({})", group, items.len());
                    egui::CollapsingHeader::new(egui::RichText::new(header).monospace())
                        .default_open(true)
                        .show(ui, |ui| {
                            for (i, name) in items {
                                let selected = self.selected_crash_log == Some(i);
                                if ui.selectable_label(selected, egui::RichText::new(format!("log {}", name)).monospace()).clicked() { open_idx = Some(i); }
                            }
                        });
                }
            });
        });
        if let Some(i) = open_idx { self.selected_crash_log = Some(i); self.load_selected_crash_log(); }

        egui::CentralPanel::default().show_inside(ui, |ui| {
            let selected_path = self.selected_crash_log.and_then(|i| self.crash_logs.get(i)).cloned();
            if let Some(path) = selected_path {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(path.display().to_string()).monospace());
                });
                let mut search_query = String::new();
                // capture selection from a read-only textedit
                let mut text_for_display = self.crash_log_text.clone();
                ui.horizontal_wrapped(|ui| {
                    ui.small("Tip: select a line/error text, right-click/copy not required; use buttons below.");
                    if ui.button("Search selected/first error online").clicked() {
                        // fallback: pick a useful line
                        let q = self.crash_log_text.lines()
                            .find(|l| l.contains("Exception") || l.contains("ERROR") || l.contains("Caused by:") || l.contains("Mixin"))
                            .unwrap_or("minecraft crash log")
                            .trim()
                            .chars().take(220).collect::<String>();
                        let url = format!("https://duckduckgo.com/?q={}", url_encode_query(&q));
                        let _ = open::that(url);
                        self.status = "Opened web search for log line.".into();
                    }
                    if ui.button("Copy visible log").clicked() {
                        ui.ctx().copy_text(self.crash_log_text.clone());
                        self.status = "Copied log text.".into();
                    }
                });
                ui.separator();
                egui::ScrollArea::both().auto_shrink([false,false]).stick_to_bottom(self.crash_logs_tail).show(ui, |ui| {
                    let mut layouter = |ui: &egui::Ui, text: &str, wrap_width: f32| log_syntax_layouter(ui, text, wrap_width);
                    let output = egui::TextEdit::multiline(&mut text_for_display)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(f32::INFINITY)
                        .desired_rows(30)
                        .code_editor()
                        .layouter(&mut layouter)
                        .show(ui);
                    // if user selected text, show a quick search button
                    if let Some(cursor) = output.cursor_range {
                        let [min, max] = [cursor.primary.ccursor.index.min(cursor.secondary.ccursor.index), cursor.primary.ccursor.index.max(cursor.secondary.ccursor.index)];
                        if max > min {
                            let selected: String = self.crash_log_text.chars().skip(min).take((max-min).min(500)).collect();
                            let selected = selected.trim().to_string();
                            if !selected.is_empty() {
                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(egui::RichText::new("Selection:").strong());
                                    ui.monospace(selected.chars().take(120).collect::<String>());
                                    if ui.button("Search selection online").clicked() {
                                        let url = format!("https://duckduckgo.com/?q={}", url_encode_query(&selected));
                                        let _ = open::that(url);
                                        self.status = "Opened web search for selected log text.".into();
                                    }
                                    if ui.button("Copy selection").clicked() {
                                        ui.ctx().copy_text(selected.clone());
                                        self.status = "Copied selection.".into();
                                    }
                                });
                            }
                        }
                    }
                });
            } else {
                ui.label("No crash/log file selected.");
                ui.small("Click Refresh to scan the loaded instance for crash-reports/logs.");
            }
        });
    }


    fn refresh_config_project(&mut self) {
        self.config_project.files.clear();
        self.selected_config = None;
        self.config_text.clear();
        self.config_dirty = false;

        let Some(mp) = self.modpack.as_ref() else { return; };

        let mut roots: Vec<(PathBuf, String, String)> = Vec::new(); // (root, source, world)
        if let Some(cfg) = &mp.config {
            roots.push((cfg.clone(), "config".to_string(), String::new()));
        }
        let defaultconfigs = mp.minecraft.join("defaultconfigs");
        if defaultconfigs.is_dir() {
            roots.push((defaultconfigs, "defaultconfigs".to_string(), String::new()));
        }
        // world/serverconfig in saves/*/serverconfig
        let saves = mp.minecraft.join("saves");
        if saves.is_dir() {
            if let Ok(rd) = std::fs::read_dir(&saves) {
                for e in rd.flatten() {
                    let p = e.path();
                    if !p.is_dir() { continue; }
                    let sc = p.join("serverconfig");
                    if sc.is_dir() {
                        let world = p.file_name().and_then(|s| s.to_str()).unwrap_or("world").to_string();
                        roots.push((sc, "world-serverconfig".to_string(), world));
                    }
                }
            }
        }

        let mut seen = std::collections::BTreeSet::new();
        for (root, source, world) in roots {
            for entry in WalkDir::new(&root).into_iter().filter_map(|e| e.ok()) {
                let p = entry.path();
                if !p.is_file() { continue; }
                let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
                let allowed = matches!(ext.as_str(),
                    "toml"|"json"|"json5"|"cfg"|"txt"|"yaml"|"yml"|"properties"|"ini"|"conf"|"snbt"|"mcmeta"|"log"|"md"|"js"|"ts"|"xml"|"lang"|"txt"|"nbt"
                );
                if !allowed { continue; }
                let rel = p.strip_prefix(&root).unwrap_or(p).to_string_lossy().replace('\\', "/");
                let key = format!("{}::{}::{}", source, world, p.display());
                if !seen.insert(key) { continue; }
                self.config_project.files.push(ConfigFileEntry {
                    path: p.to_path_buf(),
                    root: root.clone(),
                    rel,
                    source: source.clone(),
                    world: world.clone(),
                });
            }
        }

        self.config_project.files.sort_by(|a, b| {
            a.source.cmp(&b.source)
                .then(a.world.cmp(&b.world))
                .then(a.rel.to_lowercase().cmp(&b.rel.to_lowercase()))
        });
    }

    fn selected_config_entry(&self) -> Option<&ConfigFileEntry> {
        let idx = self.selected_config?;
        self.config_project.files.get(idx)
    }

    fn load_selected_config(&mut self) {
        let Some(entry) = self.selected_config_entry().cloned() else { return; };
        match std::fs::read_to_string(&entry.path) {
            Ok(mut text) => {
                const MAX: usize = 800_000;
                if text.len() > MAX {
                    let tail = text.split_off(text.len().saturating_sub(MAX));
                    text = format!("[truncated to last {} bytes]\n{}", MAX, tail);
                }
                self.config_text = text;
                self.config_dirty = false;
                self.status = format!("Opened config: {} ({})", entry.rel, entry.source);
            }
            Err(e) => {
                self.config_text = format!("Failed to read {}: {e}", entry.path.display());
                self.config_dirty = false;
                self.status = format!("Failed to open config: {e}");
            }
        }
    }

    fn save_selected_config(&mut self) {
        let Some(entry) = self.selected_config_entry().cloned() else { self.status = "No config selected.".into(); return; };
        match std::fs::write(&entry.path, &self.config_text) {
            Ok(_) => {
                self.config_dirty = false;
                self.status = format!("Saved config: {}", entry.path.display());
            }
            Err(e) => self.status = format!("Failed to save config: {e}"),
        }
    }

    fn promote_world_config_to_defaultconfigs(&mut self) {
        let Some(entry) = self.selected_config_entry().cloned() else { self.status = "No config selected.".into(); return; };
        if entry.source != "world-serverconfig" {
            self.status = "Promote is only for world serverconfig files.".into();
            return;
        }
        let Some(mp) = self.modpack.as_ref() else { self.status = "No modpack loaded.".into(); return; };
        let dest = mp.minecraft.join("defaultconfigs").join(&entry.rel);
        if let Some(parent) = dest.parent() { let _ = std::fs::create_dir_all(parent); }
        match std::fs::write(&dest, &self.config_text) {
            Ok(_) => {
                self.status = format!("Promoted to defaultconfigs: {}", dest.display());
                self.refresh_config_project();
            }
            Err(e) => self.status = format!("Failed to promote config: {e}"),
        }
    }

    fn ui_configs(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.heading("Configs");
            if ui.button("Refresh").clicked() { self.refresh_config_project(); }
            if let Some(entry) = self.selected_config_entry().cloned() {
                if ui.button("Save").clicked() { self.save_selected_config(); }
                if ui.button("Reload file").clicked() { self.load_selected_config(); }
                if ui.button("Open file location").clicked() { open_file_location(&entry.path); }
                if ui.button("Copy path").clicked() { ui.ctx().copy_text(entry.path.display().to_string()); self.status = "Copied config path.".into(); }
                if entry.source == "world-serverconfig" {
                    if ui.button("Promote to defaultconfigs").clicked() { self.promote_world_config_to_defaultconfigs(); }
                }
                if self.config_dirty { ui.colored_label(egui::Color32::YELLOW, "unsaved changes"); }
            }
        });
        ui.small("Sources: config/ (primary), defaultconfigs/ (new-world defaults), saves/<world>/serverconfig (world-specific). Edit world serverconfig for one world, then Promote to defaultconfigs for future worlds.");
        ui.separator();

        let mut open_idx: Option<usize> = None;
        let mut save_now = false;
        let mut reload_now = false;
        let mut promote_now = false;

        let panel_resp = egui::SidePanel::left("configs_list").resizable(true).default_width(self.ui_panel_size("configs_list", 340.0)).width_range(180.0..=900.0).show_inside(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Mod/search:");
                ui.text_edit_singleline(&mut self.config_filter);
            });
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.config_source_filter, ConfigSourceFilter::All, "All");
                ui.selectable_value(&mut self.config_source_filter, ConfigSourceFilter::Config, "config/");
                ui.selectable_value(&mut self.config_source_filter, ConfigSourceFilter::DefaultConfigs, "defaultconfigs/");
                ui.selectable_value(&mut self.config_source_filter, ConfigSourceFilter::WorldServerConfig, "world serverconfig");
            });
            ui.small("Nested like the real folder structure. Search matches across all 3 locations.");
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("Expand all").clicked() { self.app_state.config_tree_expanded = Some(true); self.config_tree_bulk_action = Some(true); let _ = self.app_state.save(); }
                if ui.small_button("Collapse all").clicked() { self.app_state.config_tree_expanded = Some(false); self.config_tree_bulk_action = Some(false); let _ = self.app_state.save(); }
                if ui.small_button("Reset").clicked() { self.app_state.config_tree_expanded = None; self.config_tree_bulk_action = None; self.config_tree_branch_action = None; let _ = self.app_state.save(); }
                if ui.small_button("Refresh").clicked() { self.refresh_config_project(); self.status = "Config file list refreshed.".into(); }
                ui.small(egui::RichText::new("Right-click folders/files for actions").weak());
            });
            ui.separator();

            let mut fs_actions: Vec<FsTreeAction> = Vec::new();
            egui::ScrollArea::vertical().auto_shrink([false,false]).show(ui, |ui| {
                let filter = self.config_filter.to_lowercase();
                // source/world -> nested folder tree
                let mut source_groups: std::collections::BTreeMap<String, (ConfigTreeNode, PathBuf)> = std::collections::BTreeMap::new();
                for (i, f) in self.config_project.files.iter().enumerate() {
                    let source_ok = match self.config_source_filter {
                        ConfigSourceFilter::All => true,
                        ConfigSourceFilter::Config => f.source == "config",
                        ConfigSourceFilter::DefaultConfigs => f.source == "defaultconfigs",
                        ConfigSourceFilter::WorldServerConfig => f.source == "world-serverconfig",
                    };
                    if !source_ok { continue; }
                    let hay = format!("{} {} {} {}", f.source, f.world, f.rel, f.path.display()).to_lowercase();
                    if !filter.is_empty() && !hay.contains(&filter) { continue; }

                    let source_group = if f.world.is_empty() { f.source.clone() } else { format!("{} / {}", f.source, f.world) };
                    let entry = source_groups.entry(source_group).or_insert_with(|| (ConfigTreeNode::default(), f.root.clone()));
                    let parts: Vec<&str> = f.rel.split('/').filter(|p| !p.is_empty()).collect();
                    insert_config_tree_path(&mut entry.0, &parts, i, &f.root);
                }
                // include empty directories so New Folder is visible immediately
                if filter.is_empty() {
                    let roots: Vec<(PathBuf, String, String)> = {
                        let mut v = Vec::new();
                        if let Some(mp) = self.modpack.as_ref() {
                            if let Some(cfg) = &mp.config { v.push((cfg.clone(), "config".to_string(), String::new())); }
                            let defaultconfigs = mp.minecraft.join("defaultconfigs");
                            if defaultconfigs.is_dir() { v.push((defaultconfigs, "defaultconfigs".to_string(), String::new())); }
                            let saves = mp.minecraft.join("saves");
                            if saves.is_dir() {
                                if let Ok(rd) = std::fs::read_dir(&saves) {
                                    for e in rd.flatten() {
                                        let p = e.path();
                                        if !p.is_dir() { continue; }
                                        let sc = p.join("serverconfig");
                                        if sc.is_dir() {
                                            let world = p.file_name().and_then(|s| s.to_str()).unwrap_or("world").to_string();
                                            v.push((sc, "world-serverconfig".to_string(), world));
                                        }
                                    }
                                }
                            }
                        }
                        v
                    };
                    for (root, source, world) in roots {
                        let source_ok = match self.config_source_filter {
                            ConfigSourceFilter::All => true,
                            ConfigSourceFilter::Config => source == "config",
                            ConfigSourceFilter::DefaultConfigs => source == "defaultconfigs",
                            ConfigSourceFilter::WorldServerConfig => source == "world-serverconfig",
                        };
                        if !source_ok { continue; }
                        let source_group = if world.is_empty() { source.clone() } else { format!("{} / {}", source, world) };
                        let entry = source_groups.entry(source_group.clone()).or_insert_with(|| (ConfigTreeNode::default(), root.clone()));
                        if let Ok(rd) = walkdir::WalkDir::new(&root).min_depth(1).into_iter().collect::<Result<Vec<_>, _>>() {
                            for de in rd {
                                if !de.file_type().is_dir() { continue; }
                                let rel = de.path().strip_prefix(&root).unwrap_or(de.path()).to_string_lossy().replace('\\', "/");
                                let parts: Vec<&str> = rel.split('/').filter(|p| !p.is_empty()).collect();
                                if parts.is_empty() { continue; }
                                // ensure folder node exists
                                let mut cur = &mut entry.0;
                                let mut cur_path = root.clone();
                                for part in &parts {
                                    cur_path = cur_path.join(part);
                                    let n = cur.children.entry((*part).to_string()).or_default();
                                    if n.dir_path.is_none() { n.dir_path = Some(cur_path.clone()); }
                                    cur = n;
                                }
                            }
                        }
                    }
                }

                let selected = self.selected_config;
                let dirty = self.config_dirty;
                let filter_active = !filter.is_empty();
                let bulk_action = self.config_tree_bulk_action.take();
                let branch_action = self.config_tree_branch_action.take();
                let ctx = ui.ctx().clone();

                ui.horizontal_wrapped(|ui| {
                    if ui.small_button("Expand all").clicked() { self.app_state.config_tree_expanded = Some(true); self.config_tree_bulk_action = Some(true); let _ = self.app_state.save(); }
                    if ui.small_button("Collapse all").clicked() { self.app_state.config_tree_expanded = Some(false); self.config_tree_bulk_action = Some(false); let _ = self.app_state.save(); }
                    if ui.small_button("Reset").clicked() { self.app_state.config_tree_expanded = None; self.config_tree_bulk_action = None; self.config_tree_branch_action = None; let _ = self.app_state.save(); }
                });
                ui.separator();

                for (source_group, (tree, src_root)) in &source_groups {
                    let total = count_config_tree_files(tree);
                    let source_header = format!("📁 {} ({})", source_group, total);
                    let mut ch = egui::CollapsingHeader::new(egui::RichText::new(source_header).monospace().strong())
                        .id_salt(("cfg_src", source_group.as_str()))
                        .default_open(source_group.starts_with("config") || filter_active);
                    if let Some(force) = bulk_action { ch = ch.open(Some(force)); }
                    if let Some((bid, force)) = &branch_action {
                        // force this source group or its descendants (not ancestors)
                        if source_group == bid || source_group.starts_with(&(bid.clone() + "/")) || bid == source_group { ch = ch.open(Some(*force)); }
                    }
                    let resp = ch.show(ui, |ui| {
                        render_config_tree_ui(ui, tree, &self.config_project.files, selected, dirty, &mut open_idx, filter_active, 1, source_group, bulk_action, &branch_action, &mut fs_actions, &mut self.config_tree_menu);
                    });
                    resp.header_response.context_menu(|ui| {
                        if ui.button("New file here").clicked() { fs_actions.push(FsTreeAction::NewFile { dir: src_root.clone(), is_config: true }); ui.close_menu(); }
                        if ui.button("New folder here").clicked() { fs_actions.push(FsTreeAction::NewFolder(src_root.clone())); ui.close_menu(); }
                        ui.separator();
                        if ui.button("Open folder location").clicked() { fs_actions.push(FsTreeAction::Reveal(src_root.clone())); ui.close_menu(); }
                        if ui.button("Copy folder path").clicked() { copy_to_clipboard_text(&ctx, &src_root.display().to_string()); ui.close_menu(); }
                        ui.separator();
                        if ui.button("Expand this branch").clicked() { self.config_tree_branch_action = Some((source_group.clone(), true)); ui.close_menu(); }
                        if ui.button("Collapse this branch").clicked() { self.config_tree_branch_action = Some((source_group.clone(), false)); ui.close_menu(); }
                        ui.separator();
                        if ui.button("Expand all").clicked() { self.app_state.config_tree_expanded = Some(true); self.config_tree_bulk_action = Some(true); let _ = self.app_state.save(); ui.close_menu(); }
                        if ui.button("Collapse all").clicked() { self.app_state.config_tree_expanded = Some(false); self.config_tree_bulk_action = Some(false); let _ = self.app_state.save(); ui.close_menu(); }
                    });
                }
            });

            // handle fs actions
            for act in fs_actions {
                match act {
                    FsTreeAction::OpenFile(idx) => { open_idx = Some(idx); }
                    FsTreeAction::OpenInEditor(path) => {
                        let cmd = self.app_state.external_editor_command.clone();
                        match open_in_external_editor(&cmd, &path) {
                            Ok(_) => self.status = format!("Opened in external editor: {}", path.display()),
                            Err(e) => self.status = e,
                        }
                    }
                    FsTreeAction::Reveal(path) => { open_file_location(&path); }
                    FsTreeAction::Rename(path) => {
                        let new_name = self.config_tree_menu.rename_text.trim().to_string();
                        if self.config_tree_menu.rename_path.as_ref() == Some(&path) && !new_name.is_empty() {
                            if let Some(parent) = path.parent() {
                                let dest = parent.join(&new_name);
                                if dest.exists() {
                                    self.status = format!("Rename failed: target exists: {}", dest.display());
                                } else {
                                    match std::fs::rename(&path, &dest) {
                                        Ok(_) => {
                                            let was_selected = self.selected_config.and_then(|i| self.config_project.files.get(i)).map(|f| f.path == path).unwrap_or(false);
                                            self.status = format!("Renamed to {}", dest.display());
                                            self.refresh_config_project();
                                            if was_selected {
                                                if let Some((ni,_)) = self.config_project.files.iter().enumerate().find(|(_,x)| x.path == dest) {
                                                    self.selected_config = Some(ni);
                                                    self.load_selected_config();
                                                }
                                            }
                                            self.config_tree_menu.rename_path = None;
                                            self.config_tree_menu.rename_text.clear();
                                        }
                                        Err(e) => self.status = format!("Rename failed: {e}"),
                                    }
                                }
                            }
                        } else {
                            self.config_tree_menu.rename_path = Some(path.clone());
                            self.config_tree_menu.rename_text = path.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string();
                        }
                    }
                    FsTreeAction::Delete(path) => {
                        // confirm delete
                        self.pending_delete_path = Some(path);
                    }
                    FsTreeAction::NewFile { dir, .. } => {
                        // Create immediately with a unique default name, then enter rename mode in-place.
                        let base = "new_config";
                        let mut name = format!("{base}.toml");
                        let mut n = 2;
                        while dir.join(&name).exists() { name = format!("{base}_{n}.toml"); n += 1; }
                        let dest = dir.join(&name);
                        if let Some(parent) = dest.parent() { let _ = std::fs::create_dir_all(parent); }
                        match std::fs::write(&dest, "") {
                            Ok(_) => {
                                self.status = format!("Created: {}", dest.display());
                                self.refresh_config_project();
                                // select the new file
                                if let Some((ni,_)) = self.config_project.files.iter().enumerate().find(|(_,x)| x.path == dest) {
                                    self.selected_config = Some(ni);
                                    self.config_text.clear();
                                    self.config_dirty = false;
                                }
                                self.config_tree_menu.new_item_dir = Some(dir.clone());
                                self.config_tree_menu.new_item_is_folder = false;
                                self.config_tree_menu.rename_path = Some(dest.clone());
                                self.config_tree_menu.rename_text = name;
                            }
                            Err(e) => self.status = format!("Create failed: {e}"),
                        }
                    }
                    FsTreeAction::NewFolder(dir) => {
                        // Create immediately with a unique default name, then enter rename mode in-place.
                        let base = "New folder";
                        let mut name = base.to_string();
                        let mut n = 2;
                        while dir.join(&name).exists() { name = format!("{base} {n}"); n += 1; }
                        let dest = dir.join(&name);
                        match std::fs::create_dir_all(&dest) {
                            Ok(_) => {
                                self.status = format!("Created folder: {}", dest.display());
                                self.refresh_config_project();
                                self.config_tree_menu.new_item_dir = Some(dir.clone());
                                self.config_tree_menu.new_item_name.clear();
                                self.config_tree_menu.new_item_is_folder = false;
                                self.config_tree_menu.rename_path = Some(dest.clone());
                                self.config_tree_menu.rename_text = name;
                                // expand the parent branch
                                self.config_tree_branch_action = None;
                                self.config_tree_bulk_action = None;
                                self.app_state.config_tree_expanded = None;
                                let _ = self.app_state.save();
                            }
                            Err(e) => self.status = format!("Create folder failed: {e}"),
                        }
                    }
                    FsTreeAction::CopyPath(path) => { ui.ctx().copy_text(path.display().to_string()); self.status = "Copied path.".into(); }
                    FsTreeAction::ExpandBranch(id) => { self.config_tree_branch_action = Some((id, true)); }
                    FsTreeAction::CollapseBranch(id) => { self.config_tree_branch_action = Some((id, false)); }
                }
            }

            // (inline rename/create handled inside tree rows)
        });
        self.remember_ui_panel_size("configs_list", panel_resp.response.rect.width());

        if let Some(i) = open_idx {
            if self.selected_config != Some(i) {
                if self.config_dirty {
                    self.status = "Unsaved config changes. Save before switching files.".into();
                } else {
                    self.selected_config = Some(i);
                    self.load_selected_config();
                }
            }
        }

        egui::CentralPanel::default().show_inside(ui, |ui| {
            let Some(entry) = self.selected_config_entry().cloned() else {
                ui.label("Select a config file to edit.");
                ui.small("Tip: use Mod/search to find a mod across config/, defaultconfigs/, and world serverconfig.");
                return;
            };

            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(format!("{}  ({})", entry.rel, entry.source)).strong().monospace());
                if !entry.world.is_empty() { ui.label(egui::RichText::new(format!("world: {}", entry.world)).weak()); }
                if self.config_dirty { ui.colored_label(egui::Color32::YELLOW, "unsaved"); }
                ui.separator();
                if ui.button("Save").clicked() { save_now = true; }
                if ui.button("Reload").clicked() { reload_now = true; }
                if ui.button("Open file location").clicked() { open_file_location(&entry.path); }
                if entry.source == "world-serverconfig" {
                    if ui.button("Promote to defaultconfigs").clicked() { promote_now = true; }
                }
            });
            ui.small(entry.path.display().to_string());
            ui.separator();

            let ext = entry.path.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
            let syntax = match ext.as_str() {
                "json" | "json5" | "mcmeta" => crate::code_editor::Syntax::shell(),
                "toml" => crate::code_editor::Syntax::shell(),
                "yml" | "yaml" => crate::code_editor::Syntax::shell(),
                "js" | "ts" => crate::code_editor::Syntax::javascript(),
                _ => crate::code_editor::Syntax::shell(),
            };

            let avail_h = ui.available_height().max(260.0);
            let rows = ((avail_h - 20.0) / 18.0).floor().clamp(16.0, 800.0) as usize;
            let mut editor = crate::code_editor::CodeEditor::default()
                .id_source("config_code_editor")
                .with_rows(rows)
                .with_fontsize(13.0)
                .with_theme(crate::code_editor::ColorTheme::AYU_DARK)
                .with_syntax(syntax)
                .with_numlines(true)
                .vscroll(true);
            editor = editor.desired_width(f32::INFINITY);
            editor = editor.desired_height(avail_h - 8.0);
            let out = editor.show(ui, &mut self.config_text);

            if out.response.has_focus() {
                let kb = self.app_state.keybinds.clone();
                let sel = out.cursor_range
                    .map(|r| {
                        let a = r.primary.ccursor.index;
                        let b = r.secondary.ccursor.index;
                        (a.min(b), a.max(b))
                    })
                    .unwrap_or((0usize, 0usize));
                if keybind_pressed(ui, &kb.save) {
                    self.save_selected_config();
                } else if keybind_pressed(ui, &kb.toggle_comment) {
                    let prefix = comment_prefix_for_path(Some(&entry.path));
                    let (new_text, ns, ne) = toggle_line_comments(&self.config_text, sel.0, sel.1, prefix);
                    self.config_text = new_text;
                    self.config_dirty = true;
                    if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), out.response.id) {
                        let cc = egui::text::CCursorRange::two(egui::text::CCursor::new(ns), egui::text::CCursor::new(ne));
                        state.cursor.set_char_range(Some(cc));
                        state.store(ui.ctx(), out.response.id);
                    }
                } else if keybind_pressed(ui, &kb.outdent) {
                    let (new_text, ns, ne) = indent_lines(&self.config_text, sel.0, sel.1, true);
                    self.config_text = new_text;
                    self.config_dirty = true;
                    if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), out.response.id) {
                        let cc = egui::text::CCursorRange::two(egui::text::CCursor::new(ns), egui::text::CCursor::new(ne));
                        state.cursor.set_char_range(Some(cc));
                        state.store(ui.ctx(), out.response.id);
                    }
                } else if keybind_pressed(ui, &kb.indent) && (sel.0 != sel.1 || ui.input(|i| i.modifiers.shift)) {
                    let (new_text, ns, ne) = indent_lines(&self.config_text, sel.0, sel.1, false);
                    self.config_text = new_text;
                    self.config_dirty = true;
                    if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), out.response.id) {
                        let cc = egui::text::CCursorRange::two(egui::text::CCursor::new(ns), egui::text::CCursor::new(ne));
                        state.cursor.set_char_range(Some(cc));
                        state.store(ui.ctx(), out.response.id);
                    }
                } else if keybind_pressed(ui, &kb.undo) || keybind_pressed(ui, &kb.redo) {
                    self.status = "Undo/redo history is currently tracked in the KubeJS editor.".into();
                }
            }

            if out.response.changed() {
                self.config_dirty = true;
            }
        });

        if save_now { self.save_selected_config(); }
        if reload_now { self.load_selected_config(); }
        if promote_now { self.promote_world_config_to_defaultconfigs(); }
    }

    fn ui_kubejs(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("KubeJS Workspace");
            if let Some(proj) = &self.kube_project {
                ui.label(format!("({} files)", proj.scripts.len()));
                ui.label(format!("Root: {}", proj.root.display()));
            }
        });
        ui.separator();

        let Some(proj) = self.kube_project.clone() else {
            ui.label("No kubejs folder detected. Load a modpack that contains a kubejs/ directory.");
            return;
        };

        let mut open_script: Option<usize> = None;
        let mut do_create_script = false;
        let mut fs_actions: Vec<FsTreeAction> = Vec::new();

        if self.ui.kube_browser {
        let mut panel = egui::SidePanel::left("kubejs_list").resizable(true).default_width(self.ui_panel_size("kubejs_list", 300.0)).width_range(180.0..=900.0);
        let panel_resp = panel.show_inside(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Filter:");
                ui.text_edit_singleline(&mut self.script_filter);
            });
            // (kind tabs removed; full tree shown)
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("Expand all").clicked() { self.app_state.kube_tree_expanded = Some(true); self.kube_tree_bulk_action = Some(true); let _ = self.app_state.save(); }
                if ui.small_button("Collapse all").clicked() { self.app_state.kube_tree_expanded = Some(false); self.kube_tree_bulk_action = Some(false); let _ = self.app_state.save(); }
                if ui.small_button("Reset").clicked() { self.app_state.kube_tree_expanded = None; self.kube_tree_bulk_action = None; self.kube_tree_branch_action = None; let _ = self.app_state.save(); }
                if ui.small_button("Refresh").clicked() {
                    if let Some(root) = self.kube_project.as_ref().map(|p| p.root.clone()) {
                        self.kube_project = scan_kubejs(&root).ok();
                        self.status = "KubeJS file list refreshed.".into();
                    }
                }
                ui.small(egui::RichText::new("Right-click folders/files for actions").weak());
            });
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink([false,false]).show(ui, |ui| {
                let filter = self.script_filter.to_lowercase();
                let kind_filter = self.script_kind_filter.clone();
                let mut tree = KubeTreeNode::default();
                for (i, sfile) in proj.scripts.iter().enumerate() {
                    if let Some(kind) = &kind_filter {
                        if &sfile.kind != kind { continue; }
                    }
                    if !filter.is_empty() && !sfile.rel.to_lowercase().contains(&filter) { continue; }
                    let parts: Vec<&str> = sfile.rel.split('/').filter(|p| !p.is_empty()).collect();
                    insert_kube_tree_path(&mut tree, &parts, i, &proj.root);
                }
                // include empty directories so new folders show up
                if filter.is_empty() && kind_filter.is_none() {
                    if let Ok(walk) = walkdir::WalkDir::new(&proj.root).min_depth(1).into_iter().collect::<Result<Vec<_>, _>>() {
                        for de in walk {
                            if !de.file_type().is_dir() { continue; }
                            let rel = de.path().strip_prefix(&proj.root).unwrap_or(de.path()).to_string_lossy().replace('\\', "/");
                            let parts: Vec<&str> = rel.split('/').filter(|p| !p.is_empty()).collect();
                            ensure_kube_dir_path(&mut tree, &parts, &proj.root);
                        }
                    }
                }
                let bulk_action = self.kube_tree_bulk_action.take();
                let branch_action = self.kube_tree_branch_action.take();

                fn render_kube_tree_ui(
                    ui: &mut egui::Ui,
                    node: &KubeTreeNode,
                    proj: &KubeJsProject,
                    selected: Option<usize>,
                    script_dirty: bool,
                    open_tabs: &[OpenScriptTab],
                    open_script: &mut Option<usize>,
                    filter_active: bool,
                    depth: usize,
                    parent_id: &str,
                    root: &PathBuf,
                    bulk_action: Option<bool>,
                    branch_action: &Option<(String, bool)>,
                    actions: &mut Vec<FsTreeAction>,
                    menu_state: &mut FsTreeMenuState,
                ) {
                    let mut entries: Vec<(&String, &KubeTreeNode)> = node.children.iter().collect();
                    entries.sort_by(|a,b| {
                        let a_dir = !a.1.children.is_empty() || a.1.dir_path.is_some();
                        let b_dir = !b.1.children.is_empty() || b.1.dir_path.is_some();
                        b_dir.cmp(&a_dir).then(a.0.to_lowercase().cmp(&b.0.to_lowercase()))
                    });
                    for (name, child) in entries {
                        let id = format!("{}/{}", parent_id, name);
                        let is_dir = !child.children.is_empty() || child.dir_path.is_some();
                        if is_dir {
                            let dir_path = child.dir_path.clone().unwrap_or_else(|| root.join(&id.trim_start_matches("kube_root/")));
                            let header = format!("📁 {}", name);
                            let default_open = filter_active || depth <= 1;
                            let mut ch = egui::CollapsingHeader::new(egui::RichText::new(header).monospace())
                                .id_salt(("kube_tree_dir", id.as_str()))
                                .default_open(default_open);
                            if let Some(force) = bulk_action {
                                let cid = ui.make_persistent_id(("kube_tree_dir", id.as_str()));
                                egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), cid, default_open).set_open(force);
                                ch = ch.open(Some(force));
                            }
                            if let Some((bid, force)) = branch_action {
                                if &id == bid || id.starts_with(&(bid.clone()+"/")) { 
                                    let cid = ui.make_persistent_id(("kube_tree_dir", id.as_str()));
                                    egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), cid, default_open).set_open(*force);
                                    ch = ch.open(Some(*force));
                                }
                            }
                            let resp = ch.show(ui, |ui| {
                                if menu_state.rename_path.as_ref() == Some(&dir_path) {
                                    let is_new_folder = menu_state.new_item_dir.as_ref() == Some(&dir_path) && menu_state.new_item_is_folder;
                                    ui.horizontal(|ui| {
                                        ui.label(if is_new_folder { "Name folder:" } else { "Rename folder:" });
                                        let resp = ui.text_edit_singleline(&mut menu_state.rename_text);
                                        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                        let old_name = dir_path.file_name().and_then(|s| s.to_str()).unwrap_or("");
                                        let new_name = menu_state.rename_text.trim();
                                        let ext_changed = !is_new_folder && std::path::Path::new(old_name).extension() != std::path::Path::new(new_name).extension();
                                        if ext_changed {
                                            ui.colored_label(egui::Color32::from_rgb(255, 190, 120), "Changing extension may break the file.");
                                        }
                                        if ui.small_button("Apply").clicked() || enter { actions.push(FsTreeAction::Rename(dir_path.clone())); }
                                        if ui.small_button("Cancel").clicked() { menu_state.rename_path = None; menu_state.rename_text.clear(); menu_state.new_item_dir = None; }
                                    });
                                }
                                render_kube_tree_ui(ui, child, proj, selected, script_dirty, open_tabs, open_script, filter_active, depth+1, &id, root, bulk_action, branch_action, actions, menu_state);
                            });
                            resp.header_response.context_menu(|ui| {
                                if ui.button("New file here").clicked() { actions.push(FsTreeAction::NewFile { dir: dir_path.clone(), is_config: false }); ui.close_menu(); }
                                if ui.button("New folder here").clicked() { actions.push(FsTreeAction::NewFolder(dir_path.clone())); ui.close_menu(); }
                                ui.separator();
                                if ui.button("Open folder location").clicked() { actions.push(FsTreeAction::Reveal(dir_path.clone())); ui.close_menu(); }
                                if ui.button("Copy folder path").clicked() { actions.push(FsTreeAction::CopyPath(dir_path.clone())); ui.close_menu(); }
                                ui.separator();
                                if ui.button("Expand this branch").clicked() { actions.push(FsTreeAction::ExpandBranch(id.clone())); ui.close_menu(); }
                                if ui.button("Collapse this branch").clicked() { actions.push(FsTreeAction::CollapseBranch(id.clone())); ui.close_menu(); }
                                ui.separator();
                                if ui.button("Rename folder...").clicked() { menu_state.rename_path = Some(dir_path.clone()); menu_state.rename_text = name.to_string(); ui.close_menu(); }
                                if ui.button("Delete folder").clicked() { actions.push(FsTreeAction::Delete(dir_path.clone())); ui.close_menu(); }
                            });
                        } else if let Some(i) = child.file_idx {
                            if let Some(sfile) = proj.scripts.get(i) {
                                let selected_now = selected == Some(i);
                                let icon = config_file_icon(name);
                                let mut text = format!("{} {}", icon, name);
                                let is_dirty = open_tabs.iter().any(|t| t.script_idx == i && t.dirty) || (selected_now && script_dirty);
                                if is_dirty { text.push_str(" *"); }
                                let rich = if selected_now { egui::RichText::new(text).monospace().strong().color(egui::Color32::from_rgb(140, 220, 180)) } else { egui::RichText::new(text).monospace() };
                                let row = ui.selectable_label(selected_now, rich);
                                if row.clicked() { *open_script = Some(i); }
                                let path = sfile.path.clone();
                                row.context_menu(|ui| {
                                    if ui.button("Open").clicked() { actions.push(FsTreeAction::OpenFile(i)); ui.close_menu(); }
                                    if ui.button("Open in external editor").clicked() { actions.push(FsTreeAction::OpenInEditor(path.clone())); ui.close_menu(); }
                                    if ui.button("Open file location").clicked() { actions.push(FsTreeAction::Reveal(path.clone())); ui.close_menu(); }
                                    ui.separator();
                                    if ui.button("Rename...").clicked() { menu_state.rename_path = Some(path.clone()); menu_state.rename_text = name.to_string(); ui.close_menu(); }
                                    if ui.button("Delete").clicked() { actions.push(FsTreeAction::Delete(path.clone())); ui.close_menu(); }
                                    ui.separator();
                                    let parent = path.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| root.clone());
                                    if ui.button("New file here").clicked() { actions.push(FsTreeAction::NewFile { dir: parent.clone(), is_config: false }); ui.close_menu(); }
                                    if ui.button("New folder here").clicked() { actions.push(FsTreeAction::NewFolder(parent)); ui.close_menu(); }
                                    ui.separator();
                                    if ui.button("Copy path").clicked() { actions.push(FsTreeAction::CopyPath(path.clone())); ui.close_menu(); }
                                });
                                if menu_state.rename_path.as_ref() == Some(&path) {
                                    ui.horizontal(|ui| {
                                        ui.label("Rename:");
                                        let resp = ui.text_edit_singleline(&mut menu_state.rename_text);
                                        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                        let old_name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
                                        let new_name = menu_state.rename_text.trim();
                                        let ext_changed = std::path::Path::new(old_name).extension() != std::path::Path::new(new_name).extension();
                                        if ext_changed {
                                            ui.colored_label(egui::Color32::from_rgb(255, 190, 120), "Changing extension may break the file.");
                                        }
                                        if ui.small_button("Apply").clicked() || enter { actions.push(FsTreeAction::Rename(path.clone())); }
                                        if ui.small_button("Cancel").clicked() { menu_state.rename_path = None; menu_state.rename_text.clear(); }
                                    });
                                }
                            }
                        }
                    }
                }

                render_kube_tree_ui(ui, &tree, &proj, self.selected_script, self.script_dirty, &self.open_script_tabs, &mut open_script, !filter.is_empty(), 0, "kube_root", &proj.root, bulk_action, &branch_action, &mut fs_actions, &mut self.kube_tree_menu);
            });
        });
        }

        // Handle kube file-tree context actions
        for act in fs_actions {
            match act {
                FsTreeAction::OpenFile(i) => { open_script = Some(i); }
                FsTreeAction::OpenInEditor(path) => {
                    let cmd = self.app_state.external_editor_command.clone();
                    match open_in_external_editor(&cmd, &path) {
                        Ok(_) => self.status = format!("Opened in external editor: {}", path.display()),
                        Err(e) => self.status = e,
                    }
                }
                FsTreeAction::Reveal(path) => { open_file_location(&path); }
                FsTreeAction::Rename(path) => {
                    let new_name = self.kube_tree_menu.rename_text.trim().to_string();
                    if self.kube_tree_menu.rename_path.as_ref() == Some(&path) && !new_name.is_empty() {
                        if let Some(parent) = path.parent() {
                            let dest = parent.join(&new_name);
                            if dest.exists() {
                                self.status = format!("Rename failed: target exists: {}", dest.display());
                            } else {
                                match std::fs::rename(&path, &dest) {
                                    Ok(_) => {
                                        self.status = format!("Renamed to {}", dest.display());
                                        if let Some(root) = self.kube_project.as_ref().map(|p| p.root.clone()) {
                                            self.kube_project = scan_kubejs(&root).ok();
                                        }
                                        self.kube_tree_menu.rename_path = None;
                                        self.kube_tree_menu.rename_text.clear();
                                        self.kube_tree_menu.new_item_dir = None;
                                    }
                                    Err(e) => self.status = format!("Rename failed: {e}"),
                                }
                            }
                        }
                    } else {
                        self.kube_tree_menu.rename_path = Some(path.clone());
                        self.kube_tree_menu.rename_text = path.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string();
                    }
                }
                FsTreeAction::Delete(path) => {
                    self.pending_delete_path = Some(path);
                }
                FsTreeAction::NewFile { dir, .. } => {
                    // create immediately then rename in place
                    let base = "new_file";
                    let mut name = format!("{base}.js");
                    let mut n = 2;
                    while dir.join(&name).exists() { name = format!("{base}_{n}.js"); n += 1; }
                    let dest = dir.join(&name);
                    if let Some(parent) = dest.parent() { let _ = std::fs::create_dir_all(parent); }
                    match std::fs::write(&dest, "") {
                        Ok(_) => {
                            self.status = format!("Created: {}", dest.display());
                            if let Some(root) = self.kube_project.as_ref().map(|p| p.root.clone()) { self.kube_project = scan_kubejs(&root).ok(); }
                            self.kube_tree_menu.new_item_dir = Some(dir.clone());
                            self.kube_tree_menu.new_item_name.clear();
                            self.kube_tree_menu.new_item_is_folder = false;
                            self.kube_tree_menu.rename_path = Some(dest.clone());
                            self.kube_tree_menu.rename_text = name;
                        }
                        Err(e) => self.status = format!("Create failed: {e}"),
                    }
                }
                FsTreeAction::NewFolder(dir) => {
                    let base = "New folder";
                    let mut name = base.to_string();
                    let mut n = 2;
                    while dir.join(&name).exists() { name = format!("{base} {n}"); n += 1; }
                    let dest = dir.join(&name);
                    match std::fs::create_dir_all(&dest) {
                        Ok(_) => {
                            self.status = format!("Created folder: {}", dest.display());
                            if let Some(root) = self.kube_project.as_ref().map(|p| p.root.clone()) { self.kube_project = scan_kubejs(&root).ok(); }
                            self.kube_tree_menu.new_item_dir = Some(dir.clone());
                            self.kube_tree_menu.new_item_name.clear();
                            self.kube_tree_menu.new_item_is_folder = true;
                            self.kube_tree_menu.rename_path = Some(dest.clone());
                            self.kube_tree_menu.rename_text = name;
                            self.kube_tree_branch_action = None;
                            self.kube_tree_bulk_action = None;
                        }
                        Err(e) => self.status = format!("Create folder failed: {e}"),
                    }
                }
                FsTreeAction::CopyPath(path) => { ui.ctx().copy_text(path.display().to_string()); self.status = "Copied path.".into(); }
                FsTreeAction::ExpandBranch(id) => { self.kube_tree_branch_action = Some((id, true)); }
                FsTreeAction::CollapseBranch(id) => { self.kube_tree_branch_action = Some((id, false)); }
            }
        }

        // (inline rename handled in tree rows)

        if do_create_script {
            self.create_new_script();
        }
        if let Some(i) = open_script {
            if let Some(s) = self.kube_project.as_ref().and_then(|p| p.scripts.get(i)).cloned() {
                match std::fs::read_to_string(&s.path) {
                    Ok(text) => {
                        self.selected_script = Some(i);
                        self.script_text = text.clone();
                        self.script_dirty = false;
                        self.kube_undo.clear();
                        self.kube_redo.clear();
                        self.kube_last_snapshot_text = self.script_text.clone();
                        self.kube_last_edit_at = None;
                        self.kube_log(format!("Opened script {}", s.rel));
                        self.status = format!("Opened {}", s.rel);
                    }
                    Err(e) => {
                        self.status = format!("Failed to read {}: {e}", s.rel);
                    }
                }
            }
        }

        egui::CentralPanel::default().show_inside(ui, |ui| {
            let selected_name = self.selected_script
                .and_then(|i| proj.scripts.get(i))
                .map(|s| s.rel.clone())
                .unwrap_or_else(|| "(no file selected)".to_string());

            let diagnostics = analyze_kube_script(&self.script_text);
            let error_count = diagnostics.iter().filter(|d| d.level == "error").count();
            let warn_count = diagnostics.iter().filter(|d| d.level == "warn").count();

            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(&selected_name).strong());
                if self.script_dirty { ui.colored_label(egui::Color32::YELLOW, "modified"); }
                ui.separator();
                if ui.button("Undo").clicked() { self.kube_undo_action(); }
                if ui.button("Redo").clicked() { self.kube_redo_action(); }
                if ui.button("Save").clicked() { self.save_current_script(); }
                if ui.button("Reload").clicked() {
                    if let Some(i) = self.selected_script {
                        if let Some(s) = proj.scripts.get(i) {
                            if let Ok(text) = std::fs::read_to_string(&s.path) {
                                self.kube_push_undo("Before reload from disk");
                                self.script_text = text.clone();
                                self.script_dirty = false;
                                self.kube_sync_snapshot_baseline();
                                self.kube_log(format!("Reloaded {} from disk", s.rel));
                                self.status = format!("Reloaded {}", s.rel);
                            }
                        }
                    }
                }
                if ui.button("Open folder").clicked() {
                    if let Some(i) = self.selected_script {
                        if let Some(s) = proj.scripts.get(i) {
                            if let Some(parent) = s.path.parent() { let _ = open::that(parent); }
                        }
                    }
                }
                if ui.button("File location").clicked() {
                    if let Some(i) = self.selected_script {
                        if let Some(s) = proj.scripts.get(i) {
                            open_file_location(&s.path);
                        }
                    }
                }
                ui.separator();
                let shoots_label = if self.kube_show_shoots { "Hide Shoots" } else { "Shoots (^)" };
                if ui.button(shoots_label).clicked() { self.kube_show_shoots = !self.kube_show_shoots; }

                let checker_label = if self.ui.kube_checker { "Hide Checker" } else { "Checker" };
                let checker_btn = if error_count > 0 {
                    egui::Button::new(egui::RichText::new(format!("{} ({})", checker_label, error_count)).color(egui::Color32::from_rgb(255, 140, 140)))
                } else if warn_count > 0 {
                    egui::Button::new(egui::RichText::new(format!("{} ({})", checker_label, warn_count)).color(egui::Color32::from_rgb(255, 210, 120)))
                } else {
                    egui::Button::new(checker_label)
                };
                if ui.add(checker_btn).clicked() { self.ui.kube_checker = !self.ui.kube_checker; }

                let history_label = if self.ui.kube_history { "Hide History" } else { "History" };
                if ui.button(history_label).clicked() { self.ui.kube_history = !self.ui.kube_history; }
                let find_label = if self.kube_show_find_replace { "Hide Find" } else { "Find/Replace" };
                if ui.button(find_label).clicked() { self.kube_show_find_replace = !self.kube_show_find_replace; }
                if ui.button("Format (Prettier)").clicked() { self.kube_format_with_prettier(); }
            });

            if self.kube_show_find_replace {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Find:");
                        ui.add(egui::TextEdit::singleline(&mut self.kube_find_query).desired_width(180.0));
                        ui.label("Replace:");
                        ui.add(egui::TextEdit::singleline(&mut self.kube_replace_query).desired_width(180.0));
                        if ui.button("Find next").clicked() { self.kube_find_next(); }
                        if ui.button("Replace").clicked() { self.kube_replace_one(); }
                        if ui.button("Replace all").clicked() { self.kube_replace_all(); }
                    });
                });
            }

            if self.ui.kube_checker {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Basic checker").strong());
                        ui.small("Lightweight checks (brackets/strings/common KubeJS wrapper hints).");
                        if error_count > 0 {
                            ui.colored_label(egui::Color32::from_rgb(255, 120, 120), format!("{} error(s)", error_count));
                        } else if warn_count > 0 {
                            ui.colored_label(egui::Color32::from_rgb(255, 210, 120), format!("{} warning(s)", warn_count));
                        } else {
                            ui.colored_label(egui::Color32::from_rgb(120, 220, 140), "No basic syntax issues found.");
                        }
                    });
                    egui::ScrollArea::vertical().id_salt("kube_diag_scroll").max_height(90.0).show(ui, |ui| {
                        for d in &diagnostics {
                            let prefix = match d.level { "error" => "ERROR", "warn" => "WARN", _ => "OK" };
                            let color = match d.level {
                                "error" => egui::Color32::from_rgb(255, 120, 120),
                                "warn" => egui::Color32::from_rgb(255, 210, 120),
                                _ => egui::Color32::from_rgb(120, 220, 140),
                            };
                            let line = if d.line > 0 { format!("line {}: ", d.line) } else { String::new() };
                            ui.colored_label(color, format!("[{}] {}{}", prefix, line, d.message));
                        }
                    });
                });
            }

            if self.ui.kube_history {
                self.kube_history_panel(ui);
            }

            ui.separator();

            if self.ui.kube_editor {
                self.ui_kubejs_code_editor(ui, &selected_name, &diagnostics);
            } else {
                ui.label("Code editor hidden.");
            }
        });
    }

    fn ui_kubejs_code_editor(&mut self, ui: &mut egui::Ui, selected_name: &str, _diagnostics: &[KubeDiag]) {
        if self.kube_show_shoots {
            egui::Resize::default().id_salt("kube_shoots_resize").default_height(220.0).min_height(80.0).max_height(500.0).show(ui, |ui| {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Shoots").strong());
                        ui.label(egui::RichText::new("Type ^name then space/Enter, or click Insert").weak());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Close").clicked() { self.kube_show_shoots = false; }
                        });
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Filter:");
                        ui.add(egui::TextEdit::singleline(&mut self.kube_shoot_filter).desired_width(220.0));
                    });
                    let shoots: Vec<(&str, &str, &str)> = vec![
                        ("^recipes", "ServerEvents recipes wrapper", "ServerEvents.recipes(event => {\n  \n})\n"),
                        ("^shaped", "Shaped crafting recipe", "event.shaped('minecraft:output', [\n  ' A ',\n  ' B ',\n  ' A '\n], {\n  A: 'minecraft:stone',\n  B: 'minecraft:stick'\n})\n"),
                        ("^shapeless", "Shapeless crafting recipe", "event.shapeless('minecraft:output', ['minecraft:stone', 'minecraft:stick'])\n"),
                        ("^smelting", "Smelting recipe", "event.smelting('minecraft:output', 'minecraft:input')\n"),
                        ("^blasting", "Blasting recipe", "event.blasting('minecraft:output', 'minecraft:input')\n"),
                        ("^smoking", "Smoking recipe", "event.smoking('minecraft:output', 'minecraft:input')\n"),
                        ("^campfire", "Campfire cooking recipe", "event.campfireCooking('minecraft:output', 'minecraft:input')\n"),
                        ("^stonecutting", "Stonecutting recipe", "event.stonecutting('minecraft:output', 'minecraft:input')\n"),
                        ("^smithing", "Smithing transform recipe", "event.smithing('minecraft:netherite_pickaxe', 'minecraft:netherite_upgrade_smithing_template', 'minecraft:diamond_pickaxe', 'minecraft:netherite_ingot')\n"),
                        ("^remove", "Remove recipes by output", "event.remove({ output: 'modid:item' })\n"),
                        ("^removeid", "Remove recipe by id", "event.remove({ id: 'modid:recipe_id' })\n"),
                        ("^replaceinput", "Replace input ingredient", "event.replaceInput({ input: 'modid:old' }, 'modid:old', 'modid:new')\n"),
                        ("^replaceoutput", "Replace output item", "event.replaceOutput({ output: 'modid:old' }, 'modid:old', 'modid:new')\n"),
                        ("^tags", "Item tag event", "ServerEvents.tags('item', event => {\n  event.add('forge:ingots/example', 'modid:item')\n})\n"),
                        ("^loot", "LootJS modifier", "LootJS.modifiers(event => {\n  event.addBlockLootModifier('minecraft:grass').addLoot('minecraft:wheat_seeds')\n})\n"),
                        ("^custom", "Custom recipe JSON payload", "event.custom({\n  type: 'modid:recipe_type',\n  \n})\n"),
                        ("^event.startup", "Startup registry event (item)", "StartupEvents.registry('item', event => {\n  // event.create('example_item').displayName('Example Item')\n})\n"),
                        ("^event.startup.block", "Startup registry event (block)", "StartupEvents.registry('block', event => {\n  // event.create('example_block').displayName('Example Block')\n})\n"),
                        ("^event.startup.fluid", "Startup registry event (fluid)", "StartupEvents.registry('fluid', event => {\n  // event.create('example_fluid').displayName('Example Fluid')\n})\n"),
                        ("^event.client", "Client event", "ClientEvents.loggedIn(event => {\n  \n})\n"),
                        ("^datapack", "Datapack recipe JSON (kubejs/data)", "{\n  \"type\": \"minecraft:crafting_shapeless\",\n  \"ingredients\": [\n    { \"item\": \"minecraft:stone\" }\n  ],\n  \"result\": { \"item\": \"minecraft:cobblestone\", \"count\": 1 }\n}\n"),
                        ("^lootjson", "Datapack loot table JSON (kubejs/data)", "{\n  \"type\": \"minecraft:block\",\n  \"pools\": [\n    {\n      \"rolls\": 1,\n      \"entries\": [\n        { \"type\": \"minecraft:item\", \"name\": \"minecraft:stone\" }\n      ]\n    }\n  ]\n}\n"),
                    ];
                    let filter = self.kube_shoot_filter.to_lowercase();
                    egui::Grid::new("shoots_grid").striped(true).min_col_width(80.0).show(ui, |ui| {
                        ui.strong("Shoot"); ui.strong("What it does"); ui.strong("Action"); ui.end_row();
                        for (cmd, desc, tpl) in &shoots {
                            let hay = format!("{} {}", cmd, desc).to_lowercase();
                            if !filter.is_empty() && !hay.contains(&filter) { continue; }
                            ui.monospace(*cmd);
                            ui.label(*desc);
                            if ui.small_button("Insert").clicked() {
                                self.insert_snippet(tpl);
                                self.status = format!("Inserted {}", cmd);
                            }
                            ui.end_row();
                        }
                    });
                });
            });
            ui.add_space(4.0);
        }

        // Editor (fills remaining space)
        let avail_h = ui.available_height().max(260.0);
        let rows = ((avail_h - 52.0) / 18.0).floor().clamp(24.0, 600.0) as usize;
        let mut editor = crate::code_editor::CodeEditor::default()
            .id_source("kube_code_editor_main")
            .with_rows(rows)
            .with_fontsize(13.0)
            .with_theme(crate::code_editor::ColorTheme::AYU_DARK)
            .with_syntax(crate::code_editor::Syntax::javascript())
            .with_numlines(true)
            .vscroll(true);
        editor = editor.desired_width(f32::INFINITY);
        let err_lines: Vec<usize> = _diagnostics.iter().filter(|d| d.level == "error" && d.line > 0).map(|d| d.line).collect();
        let warn_lines: Vec<usize> = _diagnostics.iter().filter(|d| d.level == "warn" && d.line > 0).map(|d| d.line).collect();
        editor = editor.error_lines(err_lines);
        editor = editor.warn_lines(warn_lines);

        let output = editor.show(ui, &mut self.script_text);
        let editor_rect = output.response.rect;
        let cursor_idx = output.cursor_range.map(|c| c.primary.ccursor.index.min(self.script_text.chars().count()));

        // Keyboard shortcuts (VS Code-like) for KubeJS editor
        if output.response.has_focus() {
            let kb = self.app_state.keybinds.clone();
            let sel = output.cursor_range
                .map(|r| {
                    let a = r.primary.ccursor.index;
                    let b = r.secondary.ccursor.index;
                    (a.min(b), a.max(b))
                })
                .or_else(|| cursor_idx.map(|c| (c, c)))
                .unwrap_or((0usize, 0usize));

            let mut handled = true;
            if keybind_pressed(ui, &kb.save) {
                self.save_current_script();
            } else if keybind_pressed(ui, &kb.find) {
                self.kube_show_find_replace = true;
                self.status = "Find: use the Find/Replace bar below the editor.".into();
            } else if keybind_pressed(ui, &kb.replace) {
                self.kube_show_find_replace = true;
                self.status = "Replace: use the Find/Replace bar below the editor.".into();
            } else if keybind_pressed(ui, &kb.undo) {
                self.kube_undo_action();
            } else if keybind_pressed(ui, &kb.redo) {
                self.kube_redo_action();
            } else if keybind_pressed(ui, &kb.toggle_comment) {
                let path = self.selected_script_path();
                let prefix = comment_prefix_for_path(path.as_deref());
                self.kube_push_undo("Toggle line comment");
                let (new_text, ns, ne) = toggle_line_comments(&self.script_text, sel.0, sel.1, prefix);
                self.script_text = new_text;
                self.script_dirty = true;
                self.kube_sync_snapshot_baseline();
                if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), output.response.id) {
                    let cc = egui::text::CCursorRange::two(egui::text::CCursor::new(ns), egui::text::CCursor::new(ne));
                    state.cursor.set_char_range(Some(cc));
                    state.store(ui.ctx(), output.response.id);
                }
                self.status = "Toggled line comment.".into();
            } else if keybind_pressed(ui, &kb.insert_line_below) {
                let cur = sel.1.min(self.script_text.chars().count());
                let cur_b = char_to_byte_idx(&self.script_text, cur);
                let line_end = self.script_text[cur_b..].find('\n').map(|i| cur_b + i).unwrap_or(self.script_text.len());
                self.kube_push_undo("Insert line below");
                self.script_text.insert(line_end, '\n');
                self.script_dirty = true;
                self.kube_sync_snapshot_baseline();
            } else if keybind_pressed(ui, &kb.insert_line_above) {
                let cur = sel.0.min(self.script_text.chars().count());
                let cur_b = char_to_byte_idx(&self.script_text, cur);
                let line_start = self.script_text[..cur_b].rfind('\n').map(|i| i + 1).unwrap_or(0);
                self.kube_push_undo("Insert line above");
                self.script_text.insert_str(line_start, "\n");
                self.script_dirty = true;
                self.kube_sync_snapshot_baseline();
            } else if keybind_pressed(ui, &kb.delete_line) {
                self.kube_push_undo("Delete line");
                let (new_text, ns, ne) = delete_selected_lines(&self.script_text, sel.0, sel.1);
                self.script_text = new_text;
                self.script_dirty = true;
                self.kube_sync_snapshot_baseline();
                if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), output.response.id) {
                    let cc = egui::text::CCursorRange::two(egui::text::CCursor::new(ns), egui::text::CCursor::new(ne));
                    state.cursor.set_char_range(Some(cc));
                    state.store(ui.ctx(), output.response.id);
                }
            } else if keybind_pressed(ui, &kb.duplicate_line_down) {
                self.kube_push_undo("Duplicate line/selection");
                let (new_text, ns, ne) = duplicate_line_or_selection(&self.script_text, sel.0, sel.1);
                self.script_text = new_text;
                self.script_dirty = true;
                self.kube_sync_snapshot_baseline();
                if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), output.response.id) {
                    let cc = egui::text::CCursorRange::two(egui::text::CCursor::new(ns), egui::text::CCursor::new(ne));
                    state.cursor.set_char_range(Some(cc));
                    state.store(ui.ctx(), output.response.id);
                }
            } else if keybind_pressed(ui, &kb.duplicate_line_up) {
                // duplicate then keep original selection position (simple: same as down for now)
                self.kube_push_undo("Duplicate line/selection up");
                let (new_text, ns, ne) = duplicate_line_or_selection(&self.script_text, sel.0, sel.1);
                self.script_text = new_text;
                self.script_dirty = true;
                self.kube_sync_snapshot_baseline();
                if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), output.response.id) {
                    let cc = egui::text::CCursorRange::two(egui::text::CCursor::new(ns), egui::text::CCursor::new(ne));
                    state.cursor.set_char_range(Some(cc));
                    state.store(ui.ctx(), output.response.id);
                }
            } else if keybind_pressed(ui, &kb.move_line_up) {
                self.kube_push_undo("Move line up");
                let (new_text, ns, ne) = move_lines(&self.script_text, sel.0, sel.1, true);
                self.script_text = new_text;
                self.script_dirty = true;
                self.kube_sync_snapshot_baseline();
                if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), output.response.id) {
                    let cc = egui::text::CCursorRange::two(egui::text::CCursor::new(ns), egui::text::CCursor::new(ne));
                    state.cursor.set_char_range(Some(cc));
                    state.store(ui.ctx(), output.response.id);
                }
            } else if keybind_pressed(ui, &kb.move_line_down) {
                self.kube_push_undo("Move line down");
                let (new_text, ns, ne) = move_lines(&self.script_text, sel.0, sel.1, false);
                self.script_text = new_text;
                self.script_dirty = true;
                self.kube_sync_snapshot_baseline();
                if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), output.response.id) {
                    let cc = egui::text::CCursorRange::two(egui::text::CCursor::new(ns), egui::text::CCursor::new(ne));
                    state.cursor.set_char_range(Some(cc));
                    state.store(ui.ctx(), output.response.id);
                }
            } else if keybind_pressed(ui, &kb.select_line) {
                let (ns, ne) = select_current_line(&self.script_text, sel.1);
                if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), output.response.id) {
                    let cc = egui::text::CCursorRange::two(egui::text::CCursor::new(ns), egui::text::CCursor::new(ne));
                    state.cursor.set_char_range(Some(cc));
                    state.store(ui.ctx(), output.response.id);
                }
            } else if keybind_pressed(ui, &kb.format) {
                self.kube_format_with_prettier();
            } else if keybind_pressed(ui, &kb.go_to_line) {
                self.status = "Go to line: use the Find bar and type line content (line jump prompt not implemented yet).".into();
            } else if keybind_pressed(ui, &kb.focus_file_filter) {
                self.status = "Tip: click the file filter box (Ctrl+P binding reserved).".into();
            } else if keybind_pressed(ui, &kb.close_tab) {
                if let Some(idx) = self.selected_script { self.kube_close_tab(idx); }
            } else if keybind_pressed(ui, &kb.outdent) {
                self.kube_push_undo("Outdent selection");
                let (new_text, ns, ne) = indent_lines(&self.script_text, sel.0, sel.1, true);
                self.script_text = new_text;
                self.script_dirty = true;
                self.kube_sync_snapshot_baseline();
                if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), output.response.id) {
                    let cc = egui::text::CCursorRange::two(egui::text::CCursor::new(ns), egui::text::CCursor::new(ne));
                    state.cursor.set_char_range(Some(cc));
                    state.store(ui.ctx(), output.response.id);
                }
            } else if keybind_pressed(ui, &kb.indent) && (sel.0 != sel.1 || ui.input(|i| i.modifiers.shift)) {
                // Indent selection/multiline; plain Tab with no selection keeps default behavior
                self.kube_push_undo("Indent selection");
                let (new_text, ns, ne) = indent_lines(&self.script_text, sel.0, sel.1, false);
                self.script_text = new_text;
                self.script_dirty = true;
                self.kube_sync_snapshot_baseline();
                if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), output.response.id) {
                    let cc = egui::text::CCursorRange::two(egui::text::CCursor::new(ns), egui::text::CCursor::new(ne));
                    state.cursor.set_char_range(Some(cc));
                    state.store(ui.ctx(), output.response.id);
                }
            } else {
                handled = false;
            }
            let _ = handled;
        }

        if output.response.changed() {
            let now = std::time::Instant::now();
            let should_push = match self.kube_last_edit_at {
                Some(last) => now.duration_since(last) > std::time::Duration::from_secs(2),
                None => true,
            };
            if should_push {
                self.kube_push_undo("Edit script text");
            }
            self.kube_last_edit_at = Some(now);
            self.script_dirty = true;

            // Shoot expansion: type ^name then space/newline to expand.
            if let Some(char_idx) = cursor_idx {
                let idx = self.script_text.char_indices().nth(char_idx).map(|(i, _)| i).unwrap_or(self.script_text.len());
                if idx > 0 {
                    let mut replacement: Option<(usize, usize, String, String)> = None;
                    {
                        let before = &self.script_text[..idx];
                        if before.ends_with(' ') || before.ends_with('\n') {
                            let trim_end = before.trim_end_matches(|c: char| c == ' ' || c == '\n' || c == '\r');
                            let tok_start = trim_end.rfind(|c: char| c.is_whitespace()).map(|p| p + 1).unwrap_or(0);
                            let tok = trim_end[tok_start..].to_string();
                            if tok.starts_with('^') {
                                if let Some(expansion) = shoot_expansion(&tok) {
                                    replacement = Some((tok_start, trim_end.len(), tok, expansion.to_string()));
                                }
                            }
                        }
                    }
                    if let Some((start_idx, end_idx, tok, expansion)) = replacement {
                        self.kube_push_undo("Expand shoot");
                        self.script_text.replace_range(start_idx..end_idx, &expansion);
                        self.script_dirty = true;
                        self.kube_sync_snapshot_baseline();
                        self.status = format!("Expanded {}", tok);
                    }
                }
            }
        }

        // Refresh ProbeJS IDs opportunistically (used by > lookup)
        self.refresh_probejs_ids(false);

        // Item lookup ("sprout"): type >partial_name to get suggestions
        let mut item_lookup: Option<(usize, usize, String)> = None; // byte start/end + query
        if let Some(char_idx) = cursor_idx {
            let byte_idx = self.script_text.char_indices().nth(char_idx).map(|(i, _)| i).unwrap_or(self.script_text.len());
            let before = &self.script_text[..byte_idx];
            // find token start (allow letters/digits/_:-./>)
            let mut start_tok = byte_idx;
            for (i, ch) in before.char_indices().rev() {
                if ch.is_alphanumeric() || ch == '_' || ch == '-' || ch == ':' || ch == '.' || ch == '/' || ch == '>' {
                    start_tok = i;
                } else {
                    break;
                }
            }
            let tok = &self.script_text[start_tok..byte_idx];
            if tok.starts_with('>') {
                let q = tok[1..].to_string();
                item_lookup = Some((start_tok, byte_idx, q));
            }
        }

        if let Some((start_idx, end_idx, query)) = item_lookup {
            let q = query.to_lowercase();
            let mut matches: Vec<(String, String)> = Vec::new(); // (id, label)
            if q.is_empty() {
                for s in ["minecraft:stone", "minecraft:iron_ingot", "minecraft:diamond", "minecraft:oak_log", "minecraft:cobblestone", "minecraft:stick"] {
                    matches.push((s.to_string(), "common".to_string()));
                }
            }
            for (id, name) in &self.mod_index.item_names {
                let idl = id.to_lowercase();
                let nl = name.to_lowercase();
                if q.is_empty() || idl.contains(&q) || nl.contains(&q) {
                    let label = if name.is_empty() { id.clone() } else { name.clone() };
                    matches.push((id.clone(), label));
                }
            }
            for ids in self.mod_index.items_by_mod.values() {
                for id in ids {
                    let idl = id.to_lowercase();
                    if q.is_empty() || idl.contains(&q) {
                        matches.push((id.clone(), String::new()));
                    }
                }
            }
            for id in &self.probejs_ids {
                let idl = id.to_lowercase();
                if q.is_empty() || idl.contains(&q) {
                    matches.push((id.clone(), "ProbeJS".to_string()));
                }
            }
            let mut seen_ids = std::collections::BTreeSet::new();
            matches.retain(|(id, _)| seen_ids.insert(id.clone()));
            matches.sort_by(|a, b| {
                let a_id = a.0.to_lowercase();
                let b_id = b.0.to_lowercase();
                let ap = a_id.starts_with(&q) || a_id.split(':').nth(1).unwrap_or("").starts_with(&q);
                let bp = b_id.starts_with(&q) || b_id.split(':').nth(1).unwrap_or("").starts_with(&q);
                bp.cmp(&ap).then_with(|| a_id.cmp(&b_id))
            });
            matches.truncate(14);

            let mut picked: Option<String> = None;
            egui::Area::new(egui::Id::new("kube_item_lookup"))
                .order(egui::Order::Foreground)
                .interactable(true)
                .fixed_pos(egui::pos2(editor_rect.min.x + 60.0, (editor_rect.min.y + 32.0).min(editor_rect.max.y - 40.0)))
                .show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_max_width(460.0);
                        ui.label(egui::RichText::new(format!("Item lookup  >{}  (click to insert)", query)).small().color(egui::Color32::from_rgb(171, 178, 191)));
                        ui.separator();
                        if matches.is_empty() {
                            ui.small(egui::RichText::new("No matches. Load/scan mods on Dashboard or use a ProbeJS dump (kubejs/probe/generated/globals.d.ts).").color(egui::Color32::from_rgb(200, 160, 120)));
                        } else {
                            egui::ScrollArea::vertical().id_salt("kube_item_lookup_scroll").max_height(240.0).show(ui, |ui| {
                                for (id, name) in &matches {
                                    let label = if name.is_empty() || name == "common" {
                                        id.clone()
                                    } else {
                                        format!("{}  —  {}", id, name)
                                    };
                                    if ui.add(egui::Button::new(egui::RichText::new(label).monospace()).frame(false)).clicked() {
                                        picked = Some(id.clone());
                                    }
                                }
                            });
                        }
                        ui.separator();
                        ui.small(egui::RichText::new("Tip: type > then item name/id, e.g. >iron_ingot (uses mod index + ProbeJS dump)").weak());
                    });
                });
            if let Some(item_id) = picked {
                self.kube_push_undo("Insert item id");
                let replacement = format!("'{}'", item_id);
                if end_idx <= self.script_text.len() && start_idx <= end_idx {
                    self.script_text.replace_range(start_idx..end_idx, &replacement);
                    self.script_dirty = true;
                    self.kube_sync_snapshot_baseline();
                    self.status = format!("Inserted item {}", item_id);
                }
            }
        }

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let line_count = self.script_text.lines().count().max(1);
            let char_count = self.script_text.chars().count();
            ui.small(egui::RichText::new(format!("Lines: {}", line_count)).color(egui::Color32::from_rgb(171, 178, 191)));
            ui.separator();
            ui.small(egui::RichText::new(format!("Chars: {}", char_count)).color(egui::Color32::from_rgb(171, 178, 191)));
            ui.separator();
            ui.small(egui::RichText::new("UTF-8").color(egui::Color32::from_rgb(171, 178, 191)));
            ui.separator();
            ui.small(egui::RichText::new("JavaScript / KubeJS").color(egui::Color32::from_rgb(171, 178, 191)));
            ui.separator();
            ui.small(egui::RichText::new("Shoots: ^recipe  Item lookup: >name").color(egui::Color32::from_rgb(120, 170, 200)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.small(egui::RichText::new("PackBench IDE").color(egui::Color32::from_rgb(120, 130, 150)));
            });
        });
    }

    fn insert_snippet(&mut self, snippet: &str) {
        self.kube_push_undo("Insert snippet");
        if !self.script_text.is_empty() && !self.script_text.ends_with('\n') {
            self.script_text.push('\n');
        }
        self.script_text.push_str(snippet);
        if !self.script_text.ends_with('\n') { self.script_text.push('\n'); }
        self.script_dirty = true;
        self.kube_log("Inserted snippet into script");
        self.kube_sync_snapshot_baseline();
    }
    fn kube_history_panel(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("History / undo").strong());
            ui.label(format!("Undo: {}  Redo: {}", self.kube_undo.len(), self.kube_redo.len()));
            ui.label("Undo/redo limit:");
            if ui.add(egui::DragValue::new(&mut self.kube_history_limit).range(10..=1000).speed(1)).changed() {
                self.kube_history_limit_clamp();
                self.kube_log(format!("Set undo/redo limit to {}", self.kube_history_limit));
            }
            ui.label("Log retention (minutes):");
            let mut mins = self.kube_log_retention_minutes as i64;
            if ui.add(egui::DragValue::new(&mut mins).range(5..=10080).speed(1)).changed() {
                self.kube_log_retention_minutes = mins.max(5) as u64;
                self.kube_prune_logs();
            }
            if ui.button("Prune logs now").clicked() { self.kube_prune_logs(); }
            if ui.button("Clear logs").clicked() { self.kube_action_log.clear(); }
        });
        ui.small("Undo/redo covers script text. Log retention only affects the visible action log.");
        egui::Frame::group(ui.style()).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("kube_action_log").max_height(110.0).stick_to_bottom(true).show(ui, |ui| {
                if self.kube_action_log.is_empty() {
                    ui.small("No actions yet.");
                } else {
                    for entry in self.kube_action_log.iter().rev().take(200) {
                        ui.small(format!("{}  {}", format_log_time(entry.ts), entry.message));
                    }
                }
            });
        });
    }

    fn ui_quests(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("FTBQuests Workspace");
            let chapters = self.quest_files.iter().filter(|f| f.kind == QuestFileKind::Chapter).count();
            ui.label(format!("{} files / {} chapters", self.quest_files.len(), chapters));
            ui.separator();
            ui.label("Mode:");
            ui.selectable_value(&mut self.quest_edit_mode, QuestEditMode::Visual, "Visual (no-code)");
            ui.selectable_value(&mut self.quest_edit_mode, QuestEditMode::Code, "Code (raw)");
            let code_label = if self.show_code_editor { "Hide code panel" } else { "Show code panel" };
            if ui.button(code_label).clicked() { self.show_code_editor = !self.show_code_editor; }
            ui.checkbox(&mut self.show_quest_map, "Show map");
        });
        ui.separator();

        if self.quest_files.is_empty() {
            ui.label("No FTBQuests data found. Load a modpack with config/ftbquests/quests (or defaultconfigs/ftbquests/quests).");
            return;
        }

        let file_list: Vec<(usize, String, QuestFileKind, usize, crate::quests::model::FileFormat)> = self.quest_files.iter().enumerate()
            .map(|(i, f)| (i, f.display_title(), f.kind.clone(), f.quest_count(), f.format)).collect();

        if self.ui.quests_browser {
        egui::SidePanel::left("quests_files").resizable(true).default_width(280.0).width_range(40.0..=1600.0).show_inside(ui, |ui| {
            ui.label("Chapters / pages");
            ui.small("Select a chapter to view its map. Quests are grouped under their chapter.");
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink([false,false]).show(ui, |ui| {
                for (i, title, kind, qcount, fmt) in &file_list {
                    match kind {
                        QuestFileKind::Chapter => {
                            let selected_file = self.selected_quest_file == Some(*i);
                            let (header, hover) = if let Some(qf) = self.quest_files.get(*i) {
                                let hint = qf.unresolved_name_hint();
                                (format!("📘 {} ({} quests)", title, qcount), hint)
                            } else {
                                (format!("📘 {} ({} quests)", title, qcount), String::new())
                            };
                            let collapsing = egui::CollapsingHeader::new(header)
                                .default_open(selected_file)
                                .id_salt(("chapter_hdr", *i))
                                .show(ui, |ui| {
                                    if ui.selectable_label(selected_file && self.selected_quest.is_none(), "Open chapter map").clicked() {
                                        self.selected_quest_file = Some(*i);
                                        self.selected_quest = None;
                                        self.selected_task = None;
                                        self.selected_reward = None;
                                        self.reload_selected_quest_editor();
                                        self.quest_message.clear();
                                    }
                                    if let Some(qf) = self.quest_files.get(*i) {
                                        let summaries = crate::quests::model::summarize_quests_with_lang(&qf.root, &qf.lang);
                                        for q in summaries {
                                            let qname = if q.title.is_empty() {
                                                if !q.subtitle.is_empty() { q.subtitle.clone() }
                                                else if !q.icon.is_empty() { q.icon.rsplit(':').next().unwrap_or("Quest").replace('_', " ") }
                                                else { format!("Quest #{}", q.index + 1) }
                                            } else { q.title.clone() };
                                            let qsel = self.selected_quest_file == Some(*i) && self.selected_quest == Some(q.index);
                                            let icon_prefix = if q.icon.is_empty() { "  • ".to_string() } else { "  ◆ ".to_string() };
                                            let resp = ui.selectable_label(qsel, format!("{}{}", icon_prefix, qname));
                                            let hover = if q.raw_title.trim().is_empty() {
                                                format!("ID: {}", q.id)
                                            } else {
                                                format!("ID: {}\nRaw title: {}", q.id, q.raw_title)
                                            };
                                            let resp = resp.on_hover_text(hover);
                                            if resp.clicked() {
                                                self.selected_quest_file = Some(*i);
                                                self.selected_quest = Some(q.index);
                                                self.selected_task = None;
                                                self.selected_reward = None;
                                                self.selected_reward_table_entry = None;
                                                self.reload_selected_quest_editor();
                                                self.quest_message.clear();
                                            }
                                        }
                                    }
                                });
                            let hdr = collapsing.header_response.on_hover_text(if hover.is_empty() { "Chapter".to_string() } else { hover.clone() });
                            if hdr.clicked() && !selected_file {
                                // selecting chapter header also opens it
                                self.selected_quest_file = Some(*i);
                                self.selected_quest = None;
                                self.selected_task = None;
                                self.selected_reward = None;
                                self.selected_reward_table_entry = None;
                                self.selected_quest_image = None;
                                self.reload_selected_quest_editor();
                                self.quest_message.clear();
                            }
                        }
                        _ => {
                            let label = match kind {
                                QuestFileKind::Data => format!("⚙ {} [{}]", title, fmt.label()),
                                QuestFileKind::ChapterGroups => format!("🗂 {} [{}]", title, fmt.label()),
                                QuestFileKind::RewardTable => format!("🎁 {} [{}]", title, fmt.label()),
                                QuestFileKind::Lang => format!("🌐 {} [{}]", title, fmt.label()),
                                QuestFileKind::Other => format!("📄 {} [{}]", title, fmt.label()),
                                QuestFileKind::Chapter => unreachable!(),
                            };
                            let selected = self.selected_quest_file == Some(*i);
                            if ui.selectable_label(selected, label).clicked() {
                                self.selected_quest_file = Some(*i);
                                self.selected_quest = None;
                                self.selected_task = None;
                                self.selected_reward = None;
                                self.selected_reward_table_entry = None;
                                self.selected_quest_image = None;
                                self.reload_selected_quest_editor();
                                self.quest_message.clear();
                            }
                        }
                    }
                }
            });
        });
        }

        if self.ui.quests_editor {
        egui::SidePanel::right("quest_detail").resizable(true).default_width(470.0).width_range(60.0..=1600.0).show_inside(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Editor").strong());
                if self.quest_editor_dirty { ui.colored_label(egui::Color32::YELLOW, "unsaved changes"); }
            });
            ui.horizontal_wrapped(|ui| {
                if ui.button("Save file to disk").clicked() { self.save_current_quest_file(); }
                if ui.button("Reload editor").clicked() { self.reload_selected_quest_editor(); self.quest_message = "Reloaded editor from in-memory file state.".into(); }
                if ui.button("Add new quest").clicked() { self.add_new_quest(); }
                if ui.button("Auto-layout grid").clicked() { self.auto_layout_selected_chapter(); }
            });
            if !self.quest_message.is_empty() {
                ui.colored_label(egui::Color32::LIGHT_BLUE, &self.quest_message);
            }
            ui.separator();

            if self.quest_edit_mode == QuestEditMode::Visual {
                self.ui_quest_visual_editor(ui);
            } else {
                ui.label("Code mode. Raw data is hidden by default; use the top button to show it.");
            }

            if self.show_code_editor {
                ui.add_space(8.0);
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Raw code (SNBT/JSON)").strong());
                    if ui.button("Apply raw to memory").clicked() { self.apply_quest_editor(); }
                });
                ui.small("Advanced: raw quest/file data. Apply to memory, then Save file to disk.");
                egui::ScrollArea::both().auto_shrink([false,false]).id_salt("quest_editor_scroll").show(ui, |ui| {
                    let _resp = ui.add(
                        egui::TextEdit::multiline(&mut self.quest_editor_raw)
                            .font(egui::TextStyle::Monospace)
                            .code_editor()
                            .desired_width(f32::INFINITY)
                            .desired_rows(24)
                            .lock_focus(true)
                    );
                });
            }

            ui.add_space(8.0);
            ui.separator();
            if self.ui.quests_assets {
                self.ui_quest_assets_panel(ui);
            } else {
                ui.small("Quest assets panel hidden.");
            }
        });
        }

        egui::CentralPanel::default().show_inside(ui, |ui| {
            let Some(qf_idx) = self.selected_quest_file else {
                ui.label("Select a quest file from the left.");
                return;
            };
            let Some(qf) = self.quest_files.get(qf_idx).cloned() else { return; };

            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(qf.display_title()).strong());
                ui.label(format!("[{}]", qf.format.label()));
                ui.small(format!("{}", qf.path.display()));
                if ui.small_button("Open file location").clicked() {
                    open_file_location(&qf.path);
                }
            });
            ui.separator();

            match qf.kind {
                QuestFileKind::Chapter => {
                    ui.horizontal(|ui| {
                        ui.label("Filter quests:");
                        ui.text_edit_singleline(&mut self.quest_filter);
                    });
                    if ui.button("Open quest file location").clicked() {
                        open_file_location(&qf.path);
                    }
                    let summaries = crate::quests::model::summarize_quests_with_lang(&qf.root, &qf.lang);
                    let filter = self.quest_filter.to_lowercase();
                    let mut clicked_quest: Option<usize> = None;
                    if self.show_quest_map {
                        let mut map_images: Vec<QuestMapImage> = Vec::new();
                        if let Some(list) = qf.root.get("images").and_then(|v| v.as_list()) {
                            for (img_idx, img) in list.iter().enumerate() {
                                let path = img.get_str("image").unwrap_or("").to_string();
                                if path.is_empty() { continue; }
                                map_images.push(QuestMapImage {
                                    index: img_idx,
                                    path: path.clone(),
                                    x: img.get_f64("x").unwrap_or(0.0),
                                    y: img.get_f64("y").unwrap_or(0.0),
                                    w: img.get_f64("width").unwrap_or(1.0),
                                    h: img.get_f64("height").unwrap_or(1.0),
                                    rotation: img.get_f64("rotation").unwrap_or(0.0),
                                    order: img.get_i64("order").unwrap_or(0),
                                });
                            }
                        }
                        map_images.sort_by_key(|m| m.order);
                        let asset_roots = self.modpack.as_ref().map(|m| m.asset_roots.clone()).unwrap_or_default();
                        ui.group(|ui| {
                            ui.label(egui::RichText::new("Quest map (x/y, 0,0 is center)").strong());
                            ui.small("Drag to pan. Scroll to zoom. Click a node to select. Chapter art images are rendered in this view.");
                            clicked_quest = self.quest_map_ui(ui, &summaries, &map_images, &asset_roots);
                        });
                        ui.add_space(6.0);
                    }
                    ui.label(egui::RichText::new("Quest list").small().weak());
                    egui::ScrollArea::vertical().auto_shrink([false,false]).id_salt("quest_list").max_height(ui.available_height().max(120.0)).show(ui, |ui| {
                        egui::Grid::new("quest_grid").striped(true).min_col_width(40.0).show(ui, |ui| {
                            ui.strong("#"); ui.strong("Title"); ui.strong("Icon"); ui.strong("Pos"); ui.strong("Deps"); ui.strong("Tasks"); ui.strong("Rewards"); ui.strong("ID"); ui.end_row();
                            for q in &summaries {
                                let hay = format!("{} {} {} {} {}", q.id, q.title, q.raw_title, q.subtitle, q.icon).to_lowercase();
                                if !filter.is_empty() && !hay.contains(&filter) { continue; }
                                let selected = self.selected_quest == Some(q.index);
                                if ui.selectable_label(selected, q.index.to_string()).clicked() {
                                    clicked_quest = Some(q.index);
                                }
                                let qname = if q.title.is_empty() {
                                    if !q.subtitle.is_empty() { q.subtitle.clone() }
                                    else if !q.icon.is_empty() { q.icon.rsplit(':').next().unwrap_or("Quest").replace('_', " ") }
                                    else { format!("Quest #{}", q.index + 1) }
                                } else { q.title.clone() };
                                let title_resp = ui.label(qname);
                                let hover = if q.raw_title.trim().is_empty() { format!("ID: {}", q.id) } else { format!("ID: {}\nRaw title: {}", q.id, q.raw_title) };
                                title_resp.on_hover_text(hover);
                                ui.label(if q.icon.is_empty() { "-" } else { &q.icon });
                                ui.label(format!("{:.1}, {:.1}", q.x, q.y));
                                ui.label(if q.dependencies.is_empty() { "-".into() } else { format!("{}", q.dependencies.len()) });
                                ui.label(q.task_count.to_string());
                                ui.label(q.reward_count.to_string());
                                ui.monospace(&q.id);
                                ui.end_row();
                            }
                        });
                    });
                    if let Some(idx) = clicked_quest {
                        self.selected_quest = Some(idx);
                        self.selected_task = None;
                        self.selected_reward = None;
                        self.selected_reward_table_entry = None;
                        self.reload_selected_quest_editor();
                    }
                }
                _ => {
                    ui.label("Non-chapter file. Use Visual mode for basic fields or the Code panel for full raw editing.");
                    ui.label("After edits: Save file to disk.");
                    if let Some(title) = qf.root.get_str("title") { ui.label(format!("title: {}", title)); }
                    if let Some(icon) = qf.root.get_str("icon") { ui.label(format!("icon: {}", icon)); }
                }
            }
        });
    }


    fn selected_quest_mut(&mut self) -> Option<&mut snbt::SnbtValue> {
        let qf_idx = self.selected_quest_file?;
        let qidx = self.selected_quest?;
        let qf = self.quest_files.get_mut(qf_idx)?;
        let quests = qf.root.get("quests")?.as_list()?;
        if qidx >= quests.len() { return None; }
        let quests = qf.root.get_mut("quests")?;
        let list = quests.as_list_mut()?;
        list.get_mut(qidx)
    }

    fn selected_quest_ref(&self) -> Option<&snbt::SnbtValue> {
        let qf_idx = self.selected_quest_file?;
        let qidx = self.selected_quest?;
        let qf = self.quest_files.get(qf_idx)?;
        qf.root.get("quests")?.as_list()?.get(qidx)
    }

    fn ui_quest_visual_editor(&mut self, ui: &mut egui::Ui) {
        let Some(qf_idx) = self.selected_quest_file else {
            ui.label("Select a quest file.");
            return;
        };
        let Some(kind) = self.quest_files.get(qf_idx).map(|f| f.kind.clone()) else { return; };

        if kind == QuestFileKind::RewardTable {
            self.ui_reward_table_editor(ui);
            return;
        }

        if kind != QuestFileKind::Chapter {
            let Some(qf) = self.quest_files.get_mut(qf_idx) else { return; };
            ui.label("Visual fields (file-level). Unknown fields are preserved.");
            ui.add_space(4.0);
            let mut changed = false;
            let mut title = qf.root.get_str("title").unwrap_or("").to_string();
            let mut icon = qf.root.get_str("icon").unwrap_or("").to_string();
            egui::Grid::new("file_fields").num_columns(2).spacing([8.0,6.0]).show(ui, |ui| {
                ui.label("Title"); if ui.text_edit_singleline(&mut title).changed() { changed = true; } ui.end_row();
                ui.label("Icon"); if ui.text_edit_singleline(&mut icon).changed() { changed = true; } ui.end_row();
            });
            if changed {
                if title.is_empty() { qf.root.remove("title"); } else { qf.root.set("title", snbt::SnbtValue::String(title)); }
                if icon.is_empty() { qf.root.remove("icon"); } else { qf.root.set("icon", snbt::SnbtValue::String(icon)); }
                self.quest_editor_dirty = true;
                self.quest_message = "Edited file fields (not saved to disk yet).".into();
                self.reload_selected_quest_editor();
                self.quest_editor_dirty = true;
            }
            ui.add_space(8.0);
            ui.small("Use the raw code panel toggle for full structure.");
            return;
        }

        let Some(qidx) = self.selected_quest else {
            ui.label("Select a quest from the list/map to edit it.");
            ui.small("Tip: click a node on the map or a row in the list.");
            return;
        };

        let Some(q) = self.selected_quest_ref().cloned() else {
            ui.label("Selected quest not found.");
            return;
        };

        let quest_id = q.get_str("id").unwrap_or("").to_string();
        let chapter_id = self.quest_files.get(qf_idx).and_then(|f| f.root.get_str("id")).unwrap_or("").to_string();
        let uses_lang = !self.quest_files.get(qf_idx).map(|f| f.lang.is_empty()).unwrap_or(true);

        ui.label(egui::RichText::new(format!("Quest #{}  ({})", qidx, if quest_id.is_empty() { "?" } else { &quest_id })).strong());
        ui.small("Edits apply to memory. Save file to disk when ready.");
        ui.add_space(6.0);

        let mut title = q.get_str("title").unwrap_or("").to_string();
        let mut subtitle = q.get_str("subtitle").unwrap_or("").to_string();
        let mut icon = model::quest_icon(&q);
        let mut x = q.get_f64("x").unwrap_or(0.0);
        let mut y = q.get_f64("y").unwrap_or(0.0);
        let mut shape = q.get_str("shape").unwrap_or("").to_string();
        let mut size = q.get_f64("size").unwrap_or(1.0);
        let mut desc = q.get("description").and_then(|v| v.as_list())
            .map(|l| l.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect::<Vec<_>>().join("\n"))
            .or_else(|| q.get_str("description").map(|s| s.to_string()))
            .unwrap_or_default();
        let mut deps = q.get("dependencies").and_then(|v| v.as_list())
            .map(|l| l.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect::<Vec<_>>().join("\n"))
            .unwrap_or_default();

        let mut changed = false;
        egui::Grid::new("quest_fields").num_columns(2).spacing([8.0,6.0]).show(ui, |ui| {
            ui.label("Title"); if ui.text_edit_singleline(&mut title).changed() { changed = true; } ui.end_row();
            ui.label("Subtitle"); if ui.text_edit_singleline(&mut subtitle).changed() { changed = true; } ui.end_row();
            ui.label("Icon (item id)"); if ui.text_edit_singleline(&mut icon).changed() { changed = true; } ui.end_row();
            ui.label("X (0 = center)"); if ui.add(egui::DragValue::new(&mut x).speed(0.1)).changed() { changed = true; } ui.end_row();
            ui.label("Y (0 = center)"); if ui.add(egui::DragValue::new(&mut y).speed(0.1)).changed() { changed = true; } ui.end_row();
            ui.label("Shape"); if ui.text_edit_singleline(&mut shape).changed() { changed = true; } ui.end_row();
            ui.label("Size"); if ui.add(egui::DragValue::new(&mut size).speed(0.1).range(0.1..=10.0)).changed() { changed = true; } ui.end_row();
        });
        ui.add_space(4.0);
        ui.label("Description (one line per entry):");
        if ui.add(egui::TextEdit::multiline(&mut desc).desired_rows(3).desired_width(f32::INFINITY)).changed() { changed = true; }
        ui.label("Dependencies (one quest ID per line):");
        if ui.add(egui::TextEdit::multiline(&mut deps).desired_rows(2).desired_width(f32::INFINITY)).changed() { changed = true; }

        if changed {
            if let Some(quest) = self.selected_quest_mut() {
                set_or_remove_str(quest, "title", &title);
                set_or_remove_str(quest, "subtitle", &subtitle);
                let existing_icon_obj = matches!(quest.get("icon"), Some(snbt::SnbtValue::Compound(_)));
                if icon.trim().is_empty() {
                    quest.remove("icon");
                } else if existing_icon_obj {
                    if let Some(snbt::SnbtValue::Compound(entries)) = quest.get_mut("icon") {
                        if let Some(e) = entries.iter_mut().find(|(k,_)| k=="id" || k=="item") { e.1 = snbt::SnbtValue::String(icon.clone()); }
                        else { entries.push(("id".into(), snbt::SnbtValue::String(icon.clone()))); }
                    }
                } else {
                    quest.set("icon", snbt::SnbtValue::String(icon.clone()));
                }
                quest.set("x", snbt::SnbtValue::Double(x));
                quest.set("y", snbt::SnbtValue::Double(y));
                set_or_remove_str(quest, "shape", &shape);
                if (size - 1.0).abs() < 0.0001 { quest.remove("size"); } else { quest.set("size", snbt::SnbtValue::Double(size)); }

                let desc_lines: Vec<snbt::SnbtValue> = desc.lines().map(|l| snbt::SnbtValue::String(l.to_string())).collect();
                if desc_lines.is_empty() { quest.remove("description"); } else { quest.set("description", snbt::SnbtValue::List(desc_lines)); }

                let dep_list: Vec<snbt::SnbtValue> = deps.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).map(|l| snbt::SnbtValue::String(l.to_string())).collect();
                if dep_list.is_empty() { quest.remove("dependencies"); } else { quest.set("dependencies", snbt::SnbtValue::List(dep_list)); }
            }
            self.quest_editor_dirty = true;
            self.quest_message = "Edited quest (not saved to disk yet).".into();
            self.reload_selected_quest_editor();
            self.quest_editor_dirty = true;
        }

        ui.add_space(8.0);
        ui.separator();
        ui.label(egui::RichText::new("Lang / names").strong());
        ui.small("Generate lang keys for this quest (useful for ATM-style packs). This writes to lang/en_us.snbt in the quest folder.");
        ui.checkbox(&mut self.allow_lang_key_overwrite, "Allow overwriting existing lang keys (dup key override)");
        if ui.button("Create/Update lang entry for this quest").clicked() {
            self.create_lang_entry_for_selected_quest();
        }
        if uses_lang && !quest_id.is_empty() {
            ui.small(format!("Title key: {} | Subtitle key: {} | Desc key: {}", model::quest_title_key(&quest_id), model::quest_subtitle_key(&quest_id), model::quest_desc_key(&quest_id)));
        } else if !quest_id.is_empty() {
            ui.small(format!("Suggested keys: {} / {}", model::quest_title_key(&quest_id), model::quest_subtitle_key(&quest_id)));
        }
        if !chapter_id.is_empty() {
            ui.small(format!("Chapter title key: {}", model::chapter_title_key(&chapter_id)));
        }

        ui.add_space(8.0);
        ui.separator();
        ui.label(egui::RichText::new("Tasks").strong());
        self.ui_quest_tasks_editor(ui);

        ui.add_space(8.0);
        ui.separator();
        ui.label(egui::RichText::new("Rewards").strong());
        self.ui_quest_rewards_editor(ui);
    }

    fn ui_reward_table_editor(&mut self, ui: &mut egui::Ui) {
        let Some(qf_idx) = self.selected_quest_file else {
            ui.label("Select a reward table file.");
            return;
        };
        let Some((path, root, format)) = self.quest_files.get(qf_idx).map(|f| (f.path.clone(), f.root.clone(), f.format)) else {
            return;
        };

        let mut root = root;
        let mut changed = false;

        ui.label(egui::RichText::new("Reward table").strong());
        ui.small(format!("{} [{}]", path.display(), format.label()));
        ui.add_space(4.0);

        let mut title = root.get_str("title").unwrap_or("").to_string();
        let mut icon = root.get("icon").map(model::item_display_id).unwrap_or_default();
        let mut loot_size = root.get_i64("loot_size").unwrap_or(1);
        let mut hide_tooltip = root.get_bool("hide_tooltip").unwrap_or(false);
        let mut use_title = root.get_bool("use_title").unwrap_or(false);

        egui::Grid::new("reward_table_fields").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
            ui.label("Title");
            if ui.text_edit_singleline(&mut title).changed() { changed = true; }
            ui.end_row();
            ui.label("Icon");
            if ui.text_edit_singleline(&mut icon).changed() { changed = true; }
            ui.end_row();
            ui.label("Loot size");
            if ui.add(egui::DragValue::new(&mut loot_size).range(1..=9999)).changed() { changed = true; }
            ui.end_row();
            ui.label("Hide tooltip");
            if ui.checkbox(&mut hide_tooltip, "").changed() { changed = true; }
            ui.end_row();
            ui.label("Use title");
            if ui.checkbox(&mut use_title, "").changed() { changed = true; }
            ui.end_row();
        });

        if title.is_empty() { root.remove("title"); } else { root.set("title", snbt::SnbtValue::String(title)); }
        if icon.is_empty() { root.remove("icon"); } else { root.set("icon", snbt::SnbtValue::String(icon)); }
        root.set("loot_size", snbt::SnbtValue::Long(loot_size.max(1)));
        if hide_tooltip { root.set("hide_tooltip", snbt::SnbtValue::Bool(true)); } else { root.remove("hide_tooltip"); }
        if use_title { root.set("use_title", snbt::SnbtValue::Bool(true)); } else { root.remove("use_title"); }

        ui.add_space(8.0);
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Rewards / loot entries").strong());
            if ui.button("+ Item").clicked() {
                let mut list = root.get("rewards").and_then(|v| v.as_list()).cloned().unwrap_or_default();
                list.push(default_reward_table_item());
                self.selected_reward_table_entry = Some(list.len().saturating_sub(1));
                root.set("rewards", snbt::SnbtValue::List(list));
                changed = true;
            }
            if ui.button("+ XP").clicked() {
                let mut list = root.get("rewards").and_then(|v| v.as_list()).cloned().unwrap_or_default();
                list.push(snbt::SnbtValue::Compound(vec![
                    ("type".into(), snbt::SnbtValue::String("xp".into())),
                    ("xp".into(), snbt::SnbtValue::Long(10)),
                ]));
                self.selected_reward_table_entry = Some(list.len().saturating_sub(1));
                root.set("rewards", snbt::SnbtValue::List(list));
                changed = true;
            }
            if ui.button("+ Command").clicked() {
                let mut list = root.get("rewards").and_then(|v| v.as_list()).cloned().unwrap_or_default();
                list.push(snbt::SnbtValue::Compound(vec![
                    ("type".into(), snbt::SnbtValue::String("command".into())),
                    ("command".into(), snbt::SnbtValue::String(String::new())),
                ]));
                self.selected_reward_table_entry = Some(list.len().saturating_sub(1));
                root.set("rewards", snbt::SnbtValue::List(list));
                changed = true;
            }
        });

        let rewards = root.get("rewards").and_then(|v| v.as_list()).cloned().unwrap_or_default();
        ui.small(format!("{} entr{} (each entry can have weight/count/random_bonus depending on type)", rewards.len(), if rewards.len() == 1 { "y" } else { "ies" }));
        if rewards.is_empty() {
            ui.label("No rewards in this table yet.");
        } else {
            egui::ScrollArea::vertical().id_salt("reward_table_entries").max_height(180.0).show(ui, |ui| {
                for (i, r) in rewards.iter().enumerate() {
                    let selected = self.selected_reward_table_entry == Some(i);
                    let label = format!("#{} {}", i, model::reward_summary(r));
                    if ui.selectable_label(selected, label).clicked() {
                        self.selected_reward_table_entry = Some(i);
                    }
                }
            });
        }

        let mut delete_idx: Option<usize> = None;
        let mut move_up: Option<usize> = None;
        let mut move_down: Option<usize> = None;
        let selected_idx = self.selected_reward_table_entry.filter(|i| *i < rewards.len());
        if let Some(ridx) = selected_idx {
            let reward = rewards[ridx].clone();
            ui.add_space(6.0);
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(format!("Entry #{}", ridx)).strong());
                    if ui.button("Move up").clicked() && ridx > 0 { move_up = Some(ridx); }
                    if ui.button("Move down").clicked() && ridx + 1 < rewards.len() { move_down = Some(ridx); }
                    if ui.button("Delete entry").clicked() { delete_idx = Some(ridx); }
                });

                let mut rtype = reward.get_str("type").unwrap_or("item").to_string();
                let mut item_id = reward.get("item").map(model::item_display_id).unwrap_or_default();
                let mut count = reward.get_i64("count").unwrap_or(1);
                let mut weight = reward.get_f64("weight").unwrap_or(1.0) as f32;
                let mut random_bonus = reward.get_i64("random_bonus").unwrap_or(0);
                let mut xp = reward.get_i64("xp").or_else(|| reward.get_i64("xp_levels")).unwrap_or(0);
                let mut command = reward.get_str("command").unwrap_or("").to_string();
                let mut table = reward.get_str("table_id").or_else(|| reward.get_str("loot_table")).unwrap_or("").to_string();
                let mut local_changed = false;

                egui::Grid::new("reward_table_entry_fields").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
                    ui.label("Type");
                    egui::ComboBox::from_id_salt("reward_table_entry_type").selected_text(&rtype).show_ui(ui, |ui| {
                        for opt in ["item", "xp", "xp_levels", "command", "loot", "random", "choice"] {
                            if ui.selectable_value(&mut rtype, opt.to_string(), opt).clicked() { local_changed = true; }
                        }
                    });
                    ui.end_row();

                    match rtype.as_str() {
                        "item" => {
                            ui.label("Item ID");
                            if ui.text_edit_singleline(&mut item_id).changed() { local_changed = true; }
                            ui.end_row();
                            ui.label("Count");
                            if ui.add(egui::DragValue::new(&mut count).range(1..=999999)).changed() { local_changed = true; }
                            ui.end_row();
                            ui.label("Weight");
                            if ui.add(egui::DragValue::new(&mut weight).range(0.0..=999999.0).speed(0.1)).changed() { local_changed = true; }
                            ui.end_row();
                            ui.label("Random bonus");
                            if ui.add(egui::DragValue::new(&mut random_bonus).range(0..=999999)).changed() { local_changed = true; }
                            ui.end_row();
                        }
                        "xp" | "xp_levels" => {
                            ui.label("Amount");
                            if ui.add(egui::DragValue::new(&mut xp).range(0..=9999999)).changed() { local_changed = true; }
                            ui.end_row();
                            ui.label("Weight");
                            if ui.add(egui::DragValue::new(&mut weight).range(0.0..=999999.0).speed(0.1)).changed() { local_changed = true; }
                            ui.end_row();
                        }
                        "command" => {
                            ui.label("Command");
                            if ui.add(egui::TextEdit::multiline(&mut command).desired_rows(2).desired_width(f32::INFINITY)).changed() { local_changed = true; }
                            ui.end_row();
                            ui.label("Weight");
                            if ui.add(egui::DragValue::new(&mut weight).range(0.0..=999999.0).speed(0.1)).changed() { local_changed = true; }
                            ui.end_row();
                        }
                        "loot" | "random" | "choice" => {
                            ui.label("Table ID");
                            if ui.text_edit_singleline(&mut table).changed() { local_changed = true; }
                            ui.end_row();
                        }
                        _ => {
                            ui.label("Fields");
                            ui.small("Use the raw code panel for this reward type.");
                            ui.end_row();
                        }
                    }
                });

                if local_changed {
                    let mut list = root.get("rewards").and_then(|v| v.as_list()).cloned().unwrap_or_default();
                    if let Some(rm) = list.get_mut(ridx) {
                        rm.set("type", snbt::SnbtValue::String(rtype.clone()));
                        match rtype.as_str() {
                            "item" => {
                                rm.set("item", snbt::SnbtValue::String(item_id.clone()));
                                if count <= 1 { rm.remove("count"); } else { rm.set("count", snbt::SnbtValue::Long(count)); }
                                if (weight - 1.0).abs() < f32::EPSILON { rm.remove("weight"); } else { rm.set("weight", snbt::SnbtValue::Double(weight as f64)); }
                                if random_bonus <= 0 { rm.remove("random_bonus"); } else { rm.set("random_bonus", snbt::SnbtValue::Long(random_bonus)); }
                                rm.remove("xp"); rm.remove("xp_levels"); rm.remove("command"); rm.remove("table_id"); rm.remove("loot_table");
                            }
                            "xp" => {
                                rm.set("xp", snbt::SnbtValue::Long(xp)); rm.remove("xp_levels");
                                if (weight - 1.0).abs() < f32::EPSILON { rm.remove("weight"); } else { rm.set("weight", snbt::SnbtValue::Double(weight as f64)); }
                                rm.remove("item"); rm.remove("count"); rm.remove("random_bonus"); rm.remove("command"); rm.remove("table_id"); rm.remove("loot_table");
                            }
                            "xp_levels" => {
                                rm.set("xp_levels", snbt::SnbtValue::Long(xp)); rm.remove("xp");
                                if (weight - 1.0).abs() < f32::EPSILON { rm.remove("weight"); } else { rm.set("weight", snbt::SnbtValue::Double(weight as f64)); }
                                rm.remove("item"); rm.remove("count"); rm.remove("random_bonus"); rm.remove("command"); rm.remove("table_id"); rm.remove("loot_table");
                            }
                            "command" => {
                                rm.set("command", snbt::SnbtValue::String(command));
                                if (weight - 1.0).abs() < f32::EPSILON { rm.remove("weight"); } else { rm.set("weight", snbt::SnbtValue::Double(weight as f64)); }
                                rm.remove("item"); rm.remove("count"); rm.remove("random_bonus"); rm.remove("xp"); rm.remove("xp_levels"); rm.remove("table_id"); rm.remove("loot_table");
                            }
                            "loot" | "random" | "choice" => {
                                rm.set("table_id", snbt::SnbtValue::String(table));
                                rm.remove("item"); rm.remove("count"); rm.remove("random_bonus"); rm.remove("xp"); rm.remove("xp_levels"); rm.remove("command"); rm.remove("loot_table");
                            }
                            _ => {}
                        }
                    }
                    root.set("rewards", snbt::SnbtValue::List(list));
                    changed = true;
                }
                ui.small("For NBT/components/advanced fields, use the raw code panel.");
            });
        } else {
            ui.small("Select an entry to edit.");
        }

        if let Some(idx) = delete_idx {
            let mut list = root.get("rewards").and_then(|v| v.as_list()).cloned().unwrap_or_default();
            if idx < list.len() { list.remove(idx); }
            root.set("rewards", snbt::SnbtValue::List(list));
            self.selected_reward_table_entry = None;
            changed = true;
        }
        if let Some(idx) = move_up {
            let mut list = root.get("rewards").and_then(|v| v.as_list()).cloned().unwrap_or_default();
            if idx > 0 && idx < list.len() { list.swap(idx - 1, idx); self.selected_reward_table_entry = Some(idx - 1); }
            root.set("rewards", snbt::SnbtValue::List(list));
            changed = true;
        }
        if let Some(idx) = move_down {
            let mut list = root.get("rewards").and_then(|v| v.as_list()).cloned().unwrap_or_default();
            if idx + 1 < list.len() { list.swap(idx, idx + 1); self.selected_reward_table_entry = Some(idx + 1); }
            root.set("rewards", snbt::SnbtValue::List(list));
            changed = true;
        }

        if changed {
            if let Some(qf) = self.quest_files.get_mut(qf_idx) {
                qf.root = root;
            }
            self.quest_editor_dirty = true;
            self.quest_message = "Edited reward table (not saved to disk yet).".into();
            self.reload_selected_quest_editor();
            self.quest_editor_dirty = true;
        }
    }

    fn ui_quest_tasks_editor(&mut self, ui: &mut egui::Ui) {
        let Some(q) = self.selected_quest_ref().cloned() else { return; };
        let tasks = q.get("tasks").and_then(|v| v.as_list()).cloned().unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            ui.small(format!("{} task(s)", tasks.len()));
            if ui.button("+ Item").clicked() { self.add_task("item"); }
            if ui.button("+ Checkmark").clicked() { self.add_task("checkmark"); }
            if ui.button("+ Kill").clicked() { self.add_task("kill"); }
            if ui.button("+ Advancement").clicked() { self.add_task("advancement"); }
        });
        for (i, t) in tasks.iter().enumerate() {
            let selected = self.selected_task == Some(i);
            let label = format!("#{} {}", i, model::task_summary(t));
            if ui.selectable_label(selected, label).clicked() { self.selected_task = Some(i); }
        }
        let Some(tidx) = self.selected_task else { ui.small("Select a task to edit."); return; };
        if tidx >= tasks.len() { self.selected_task = None; return; }
        let task = tasks[tidx].clone();
        ui.add_space(4.0);
        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(format!("Task #{}", tidx)).strong());
                if ui.button("Delete task").clicked() { self.delete_task(tidx); return; }
            });
            let mut task_type = task.get_str("type").unwrap_or("item").to_string();
            let mut changed = false;
            egui::Grid::new("task_type_grid").num_columns(2).spacing([8.0,4.0]).show(ui, |ui| {
                ui.label("Type");
                egui::ComboBox::from_id_salt("task_type").selected_text(&task_type).show_ui(ui, |ui| {
                    for opt in ["item","checkmark","kill","advancement","xp","dimension","observation","location"] {
                        if ui.selectable_value(&mut task_type, opt.to_string(), opt).clicked() { changed = true; }
                    }
                });
                ui.end_row();
            });
            let mut item_id = task.get("item").map(model::item_display_id).unwrap_or_default();
            let mut count = task.get_i64("count").unwrap_or(1);
            let mut entity = task.get_str("entity").unwrap_or("").to_string();
            let mut value = task.get_i64("value").unwrap_or(1);
            let mut advancement = task.get_str("advancement").unwrap_or("").to_string();
            let mut dimension = task.get_str("dimension").unwrap_or("").to_string();
            egui::Grid::new("task_fields2").num_columns(2).spacing([8.0,4.0]).show(ui, |ui| {
                match task_type.as_str() {
                    "item" => {
                        ui.label("Item ID"); if ui.text_edit_singleline(&mut item_id).changed() { changed = true; } ui.end_row();
                        ui.label("Count"); if ui.add(egui::DragValue::new(&mut count).range(1..=999999)).changed() { changed = true; } ui.end_row();
                    }
                    "kill" => {
                        ui.label("Entity"); if ui.text_edit_singleline(&mut entity).changed() { changed = true; } ui.end_row();
                        ui.label("Value"); if ui.add(egui::DragValue::new(&mut value).range(1..=999999)).changed() { changed = true; } ui.end_row();
                    }
                    "advancement" => { ui.label("Advancement"); if ui.text_edit_singleline(&mut advancement).changed() { changed = true; } ui.end_row(); }
                    "xp" => { ui.label("XP value"); if ui.add(egui::DragValue::new(&mut value).range(0..=9999999)).changed() { changed = true; } ui.end_row(); }
                    "dimension" => { ui.label("Dimension"); if ui.text_edit_singleline(&mut dimension).changed() { changed = true; } ui.end_row(); }
                    _ => { ui.label("Fields"); ui.small("Use raw code panel for this task type."); ui.end_row(); }
                }
            });
            if changed {
                if let Some(qm) = self.selected_quest_mut() {
                    if let Some(snbt::SnbtValue::List(list)) = qm.get_mut("tasks") {
                        if let Some(taskm) = list.get_mut(tidx) {
                            taskm.set("type", snbt::SnbtValue::String(task_type.clone()));
                            match task_type.as_str() {
                                "item" => {
                                    let had_obj = matches!(taskm.get("item"), Some(snbt::SnbtValue::Compound(_)));
                                    if had_obj {
                                        if let Some(snbt::SnbtValue::Compound(entries)) = taskm.get_mut("item") {
                                            if let Some(e) = entries.iter_mut().find(|(k,_)| k=="id" || k=="item") { e.1 = snbt::SnbtValue::String(item_id.clone()); }
                                            else { entries.push(("id".into(), snbt::SnbtValue::String(item_id.clone()))); }
                                        }
                                    } else {
                                        taskm.set("item", snbt::SnbtValue::String(item_id.clone()));
                                    }
                                    if count <= 1 { taskm.remove("count"); } else { taskm.set("count", snbt::SnbtValue::Long(count)); }
                                }
                                "kill" => { taskm.set("entity", snbt::SnbtValue::String(entity)); taskm.set("value", snbt::SnbtValue::Long(value)); }
                                "advancement" => { taskm.set("advancement", snbt::SnbtValue::String(advancement)); }
                                "xp" => { taskm.set("value", snbt::SnbtValue::Long(value)); }
                                "dimension" => { taskm.set("dimension", snbt::SnbtValue::String(dimension)); }
                                _ => {}
                            }
                        }
                    }
                }
                self.quest_editor_dirty = true;
                self.quest_message = "Edited task (not saved to disk yet).".into();
                self.reload_selected_quest_editor();
                self.quest_editor_dirty = true;
            }
            ui.small("For complex task fields (NBT matchers, etc.) use the raw code panel.");
        });
    }

    fn create_lang_entry_for_selected_quest(&mut self) {
        let Some(qf_idx) = self.selected_quest_file else { self.quest_message = "Select a chapter first.".into(); return; };
        let Some(quest_idx) = self.selected_quest else { self.quest_message = "Select a quest first.".into(); return; };
        let (chapter_path, chapter_root) = {
            let Some(qf) = self.quest_files.get(qf_idx) else { return; };
            (qf.path.clone(), qf.root.clone())
        };
        let Some(quests) = chapter_root.get("quests").and_then(|v| v.as_list()) else {
            self.quest_message = "Selected file has no quests list.".into(); return;
        };
        let Some(q) = quests.get(quest_idx) else { self.quest_message = "Quest not found.".into(); return; };

        let quest_id = q.get_str("id").unwrap_or("").trim().to_string();
        if quest_id.is_empty() {
            self.quest_message = "Quest has no id; cannot generate lang keys.".into();
            return;
        }

        let title = q.get_str("title").unwrap_or("").trim().to_string();
        let subtitle = q.get_str("subtitle").unwrap_or("").trim().to_string();
        let desc = q.get("description").and_then(|v| v.as_list())
            .map(|l| l.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect::<Vec<_>>().join("\n"))
            .or_else(|| q.get_str("description").map(|s| s.to_string()))
            .unwrap_or_default();

        if title.is_empty() && subtitle.is_empty() && desc.trim().is_empty() {
            self.quest_message = "Nothing to write: set a title/subtitle/description first.".into();
            return;
        }

        // Resolve quest dir (contains chapters/, lang/, data.snbt etc.)
        let quest_dir = chapter_path.parent().and_then(|p| p.parent()).map(|p| p.to_path_buf());
        let Some(quest_dir) = quest_dir else {
            self.quest_message = "Could not resolve quest directory for lang file.".into();
            return;
        };
        let lang_dir = quest_dir.join("lang");
        let lang_file = lang_dir.join("en_us.snbt");
        if let Err(e) = std::fs::create_dir_all(&lang_dir) {
            self.quest_message = format!("Failed to create lang dir: {e}").into();
            return;
        }

        let mut root = if lang_file.exists() {
            match std::fs::read_to_string(&lang_file) {
                Ok(text) => match crate::util::snbt::parse(&text) {
                    Ok(v) => v,
                    Err(e) => { self.quest_message = format!("Failed to parse {}: {e:#}", lang_file.display()); return; }
                },
                Err(e) => { self.quest_message = format!("Failed to read {}: {e}", lang_file.display()); return; }
            }
        } else {
            crate::util::snbt::SnbtValue::Compound(Vec::new())
        };

        let mut entries = match &root {
            crate::util::snbt::SnbtValue::Compound(m) => m.clone(),
            _ => { self.quest_message = "en_us.snbt root is not a compound/object; refusing to overwrite.".into(); return; }
        };

        let mut dupes: Vec<String> = Vec::new();
        let mut to_set: Vec<(String, String)> = Vec::new();
        let title_key = model::quest_title_key(&quest_id);
        let subtitle_key = model::quest_subtitle_key(&quest_id);
        let desc_key = model::quest_desc_key(&quest_id);

        if !title.is_empty() { to_set.push((title_key.clone(), title.clone())); }
        if !subtitle.is_empty() { to_set.push((subtitle_key.clone(), subtitle.clone())); }
        if !desc.trim().is_empty() { to_set.push((desc_key.clone(), desc.clone())); }

        // Also add chapter title key if chapter has a literal title and an id
        if let Some(ch_id) = chapter_root.get_str("id") {
            if let Some(ch_title) = chapter_root.get_str("title") {
                if !ch_title.trim().is_empty() && !ch_title.trim().starts_with('{') {
                    to_set.push((model::chapter_title_key(ch_id), ch_title.trim().to_string()));
                }
            }
        }

        for (k, _) in &to_set {
            if entries.iter().any(|(ek, _)| ek == k) {
                dupes.push(k.clone());
            }
        }
        if !dupes.is_empty() && !self.allow_lang_key_overwrite {
            dupes.sort();
            dupes.dedup();
            self.quest_message = format!("Duplicate lang key(s) exist (not written): {}. Enable 'Allow overwriting existing lang keys' to replace them.", dupes.join(", "));
            return;
        }

        for (k, v) in &to_set {
            if let Some(existing) = entries.iter_mut().find(|(ek, _)| ek == k) {
                existing.1 = crate::util::snbt::SnbtValue::String(v.clone());
            } else {
                entries.push((k.clone(), crate::util::snbt::SnbtValue::String(v.clone())));
            }
        }
        // Keep stable-ish ordering: sort by key
        entries.sort_by(|a,b| a.0.cmp(&b.0));
        root = crate::util::snbt::SnbtValue::Compound(entries);

        let text = crate::util::snbt::to_pretty_snbt(&root);
        if let Err(e) = std::fs::write(&lang_file, text) {
            self.quest_message = format!("Failed to write {}: {e}", lang_file.display());
            return;
        }

        // Update quest/chapter fields to reference keys (so it works in lang-based packs)
        if let Some(qf) = self.quest_files.get_mut(qf_idx) {
            if let Some(quests_val) = qf.root.get_mut("quests") {
                if let Some(list) = quests_val.as_list_mut() {
                    if let Some(quest_mut) = list.get_mut(quest_idx) {
                        if !title.is_empty() { quest_mut.set("title", crate::util::snbt::SnbtValue::String(title_key.clone())); }
                        if !subtitle.is_empty() { quest_mut.set("subtitle", crate::util::snbt::SnbtValue::String(subtitle_key.clone())); }
                        if !desc.trim().is_empty() {
                            // keep as list of lines when multiline
                            let lines: Vec<crate::util::snbt::SnbtValue> = desc.lines().map(|l| crate::util::snbt::SnbtValue::String(l.to_string())).collect();
                            if lines.len() <= 1 {
                                quest_mut.set("description", crate::util::snbt::SnbtValue::String(desc_key.clone()));
                            } else {
                                // store key as single string reference (common in some packs) for simplicity
                                quest_mut.set("description", crate::util::snbt::SnbtValue::String(desc_key.clone()));
                            }
                        }
                    }
                }
            }
            // also set chapter title key if applied
            if let Some(ch_id) = qf.root.get_str("id").map(|s| s.to_string()) {
                if let Some(ch_title) = qf.root.get_str("title") {
                    if !ch_title.trim().is_empty() && !ch_title.trim().starts_with('{') {
                        let key = model::chapter_title_key(&ch_id);
                        qf.root.set("title", crate::util::snbt::SnbtValue::String(key));
                    }
                }
            }
            qf.lang.insert(title_key.clone(), title.clone());
            qf.lang.insert(subtitle_key.clone(), subtitle.clone());
            if !desc.trim().is_empty() { qf.lang.insert(desc_key.clone(), desc.clone()); }
        }

        self.quest_editor_dirty = true;
        self.reload_selected_quest_editor();
        self.quest_editor_dirty = true;
        self.quest_message = format!("Wrote lang entries to {} and set quest to use lang keys. Save the chapter file to persist key refs.", lang_file.display());
    }

    fn ui_quest_rewards_editor(&mut self, ui: &mut egui::Ui) {
        let Some(q) = self.selected_quest_ref().cloned() else { return; };
        let rewards = q.get("rewards").and_then(|v| v.as_list()).cloned().unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            ui.small(format!("{} reward(s)", rewards.len()));
            if ui.button("+ Item").clicked() { self.add_reward("item"); }
            if ui.button("+ XP").clicked() { self.add_reward("xp"); }
            if ui.button("+ Command").clicked() { self.add_reward("command"); }
            if ui.button("+ Loot").clicked() { self.add_reward("loot"); }
        });
        for (i, r) in rewards.iter().enumerate() {
            let selected = self.selected_reward == Some(i);
            let label = format!("#{} {}", i, model::reward_summary(r));
            if ui.selectable_label(selected, label).clicked() { self.selected_reward = Some(i); }
        }
        let Some(ridx) = self.selected_reward else { ui.small("Select a reward to edit."); return; };
        if ridx >= rewards.len() { self.selected_reward = None; return; }
        let reward = rewards[ridx].clone();
        ui.add_space(4.0);
        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(format!("Reward #{}", ridx)).strong());
                if ui.button("Delete reward").clicked() { self.delete_reward(ridx); return; }
            });
            let mut rtype = reward.get_str("type").unwrap_or("item").to_string();
            let mut changed = false;
            egui::Grid::new("reward_type").num_columns(2).spacing([8.0,4.0]).show(ui, |ui| {
                ui.label("Type");
                egui::ComboBox::from_id_salt("reward_type").selected_text(&rtype).show_ui(ui, |ui| {
                    for opt in ["item","xp","xp_levels","command","loot","random","choice"] {
                        if ui.selectable_value(&mut rtype, opt.to_string(), opt).clicked() { changed = true; }
                    }
                });
                ui.end_row();
            });
            let mut item_id = reward.get("item").map(model::item_display_id).unwrap_or_default();
            let mut count = reward.get_i64("count").unwrap_or(1);
            let mut xp = reward.get_i64("xp").or_else(|| reward.get_i64("xp_levels")).unwrap_or(0);
            let mut command = reward.get_str("command").unwrap_or("").to_string();
            let mut table = reward.get_str("table_id").or_else(|| reward.get_str("loot_table")).unwrap_or("").to_string();
            egui::Grid::new("reward_fields").num_columns(2).spacing([8.0,4.0]).show(ui, |ui| {
                match rtype.as_str() {
                    "item" => {
                        ui.label("Item ID"); if ui.text_edit_singleline(&mut item_id).changed() { changed = true; } ui.end_row();
                        ui.label("Count"); if ui.add(egui::DragValue::new(&mut count).range(1..=999999)).changed() { changed = true; } ui.end_row();
                    }
                    "xp" | "xp_levels" => { ui.label("Amount"); if ui.add(egui::DragValue::new(&mut xp).range(0..=9999999)).changed() { changed = true; } ui.end_row(); }
                    "command" => { ui.label("Command"); if ui.add(egui::TextEdit::multiline(&mut command).desired_rows(2).desired_width(f32::INFINITY)).changed() { changed = true; } ui.end_row(); }
                    "loot" | "random" | "choice" => { ui.label("Table ID"); if ui.text_edit_singleline(&mut table).changed() { changed = true; } ui.end_row(); }
                    _ => { ui.label("Fields"); ui.small("Use raw code panel for this reward type."); ui.end_row(); }
                }
            });
            if changed {
                if let Some(qm) = self.selected_quest_mut() {
                    if let Some(snbt::SnbtValue::List(list)) = qm.get_mut("rewards") {
                        if let Some(rm) = list.get_mut(ridx) {
                            rm.set("type", snbt::SnbtValue::String(rtype.clone()));
                            match rtype.as_str() {
                                "item" => {
                                    let had_obj = matches!(rm.get("item"), Some(snbt::SnbtValue::Compound(_)));
                                    if had_obj {
                                        if let Some(snbt::SnbtValue::Compound(entries)) = rm.get_mut("item") {
                                            if let Some(e) = entries.iter_mut().find(|(k,_)| k=="id" || k=="item") { e.1 = snbt::SnbtValue::String(item_id.clone()); }
                                            else { entries.push(("id".into(), snbt::SnbtValue::String(item_id.clone()))); }
                                            if let Some(e) = entries.iter_mut().find(|(k,_)| k=="count" || k=="Count") { e.1 = snbt::SnbtValue::Long(count); }
                                        }
                                    } else {
                                        rm.set("item", snbt::SnbtValue::String(item_id.clone()));
                                    }
                                    if count <= 1 { rm.remove("count"); } else { rm.set("count", snbt::SnbtValue::Long(count)); }
                                }
                                "xp" => { rm.set("xp", snbt::SnbtValue::Long(xp)); rm.remove("xp_levels"); }
                                "xp_levels" => { rm.set("xp_levels", snbt::SnbtValue::Long(xp)); rm.remove("xp"); }
                                "command" => { rm.set("command", snbt::SnbtValue::String(command)); }
                                "loot" | "random" | "choice" => { rm.set("table_id", snbt::SnbtValue::String(table)); }
                                _ => {}
                            }
                        }
                    }
                }
                self.quest_editor_dirty = true;
                self.quest_message = "Edited reward (not saved to disk yet).".into();
                self.reload_selected_quest_editor();
                self.quest_editor_dirty = true;
            }
            ui.small("For complex reward fields (NBT/components) use the raw code panel.");
        });
    }

    fn add_task(&mut self, task_type: &str) {
        let id = make_hex_id();
        let task = match task_type {
            "checkmark" => snbt::SnbtValue::Compound(vec![
                ("id".into(), snbt::SnbtValue::String(make_hex_id())),
                ("type".into(), snbt::SnbtValue::String("checkmark".into())),
            ]),
            "kill" => snbt::SnbtValue::Compound(vec![
                ("id".into(), snbt::SnbtValue::String(id)),
                ("type".into(), snbt::SnbtValue::String("kill".into())),
                ("entity".into(), snbt::SnbtValue::String("minecraft:zombie".into())),
                ("value".into(), snbt::SnbtValue::Long(1)),
            ]),
            "advancement" => snbt::SnbtValue::Compound(vec![
                ("id".into(), snbt::SnbtValue::String(id)),
                ("type".into(), snbt::SnbtValue::String("advancement".into())),
                ("advancement".into(), snbt::SnbtValue::String("minecraft:story/root".into())),
                ("criterion".into(), snbt::SnbtValue::String("".into())),
            ]),
            _ => snbt::SnbtValue::Compound(vec![
                ("id".into(), snbt::SnbtValue::String(id)),
                ("type".into(), snbt::SnbtValue::String("item".into())),
                ("item".into(), snbt::SnbtValue::String("minecraft:stone".into())),
            ]),
        };
        if let Some(q) = self.selected_quest_mut() {
            let mut list = q.get("tasks").and_then(|v| v.as_list()).cloned().unwrap_or_default();
            list.push(task);
            q.set("tasks", snbt::SnbtValue::List(list.clone()));
            self.selected_task = Some(list.len().saturating_sub(1));
        }
        self.quest_editor_dirty = true;
        self.quest_message = "Added task (not saved to disk yet).".into();
        self.reload_selected_quest_editor();
        self.quest_editor_dirty = true;
    }

    fn delete_task(&mut self, idx: usize) {
        if let Some(q) = self.selected_quest_mut() {
            let mut list = q.get("tasks").and_then(|v| v.as_list()).cloned().unwrap_or_default();
            if idx < list.len() { list.remove(idx); }
            q.set("tasks", snbt::SnbtValue::List(list));
        }
        self.selected_task = None;
        self.quest_editor_dirty = true;
        self.quest_message = "Deleted task (not saved to disk yet).".into();
        self.reload_selected_quest_editor();
        self.quest_editor_dirty = true;
    }

    fn add_reward(&mut self, reward_type: &str) {
        let id = make_hex_id();
        let reward = match reward_type {
            "xp" => snbt::SnbtValue::Compound(vec![
                ("id".into(), snbt::SnbtValue::String(id)),
                ("type".into(), snbt::SnbtValue::String("xp".into())),
                ("xp".into(), snbt::SnbtValue::Long(10)),
            ]),
            "command" => snbt::SnbtValue::Compound(vec![
                ("id".into(), snbt::SnbtValue::String(id)),
                ("type".into(), snbt::SnbtValue::String("command".into())),
                ("command".into(), snbt::SnbtValue::String("".into())),
            ]),
            "loot" | "random" | "choice" => snbt::SnbtValue::Compound(vec![
                ("id".into(), snbt::SnbtValue::String(id)),
                ("type".into(), snbt::SnbtValue::String(reward_type.into())),
                ("table_id".into(), snbt::SnbtValue::String("".into())),
            ]),
            _ => snbt::SnbtValue::Compound(vec![
                ("id".into(), snbt::SnbtValue::String(id)),
                ("type".into(), snbt::SnbtValue::String("item".into())),
                ("item".into(), snbt::SnbtValue::String("minecraft:stone".into())),
            ]),
        };
        if let Some(q) = self.selected_quest_mut() {
            let mut list = q.get("rewards").and_then(|v| v.as_list()).cloned().unwrap_or_default();
            list.push(reward);
            q.set("rewards", snbt::SnbtValue::List(list.clone()));
            self.selected_reward = Some(list.len().saturating_sub(1));
        }
        self.quest_editor_dirty = true;
        self.quest_message = "Added reward (not saved to disk yet).".into();
        self.reload_selected_quest_editor();
        self.quest_editor_dirty = true;
    }

    fn delete_reward(&mut self, idx: usize) {
        if let Some(q) = self.selected_quest_mut() {
            let mut list = q.get("rewards").and_then(|v| v.as_list()).cloned().unwrap_or_default();
            if idx < list.len() { list.remove(idx); }
            q.set("rewards", snbt::SnbtValue::List(list));
        }
        self.selected_reward = None;
        self.quest_editor_dirty = true;
        self.quest_message = "Deleted reward (not saved to disk yet).".into();
        self.reload_selected_quest_editor();
        self.quest_editor_dirty = true;
    }


    fn ui_quest_assets_panel(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new("Quest assets (icons + art)").strong());
        ui.small("Shows chapter image art (images[]) and icon references used by quests/chapter. Click a path to copy it.");
        ui.horizontal(|ui| {
            ui.label("Filter:");
            ui.text_edit_singleline(&mut self.quest_asset_filter);
        });

        let Some(qf_idx) = self.selected_quest_file else { ui.small("No file selected."); return; };
        let Some(qf) = self.quest_files.get(qf_idx).cloned() else { return; };

        let mut images: Vec<(String, String)> = Vec::new(); // (label, path)
        let mut icons: Vec<String> = Vec::new();

        // chapter-level icon
        if let Some(icon) = qf.root.get("icon") {
            let id = model::item_display_id(icon);
            if !id.is_empty() { icons.push(id); }
        }

        // chapter images[] (quest art)
        if let Some(list) = qf.root.get("images").and_then(|v| v.as_list()) {
            for (i, img) in list.iter().enumerate() {
                let path = img.get_str("image").unwrap_or("").to_string();
                if path.is_empty() { continue; }
                let w = img.get_f64("width").unwrap_or(0.0);
                let h = img.get_f64("height").unwrap_or(0.0);
                let x = img.get_f64("x").unwrap_or(0.0);
                let y = img.get_f64("y").unwrap_or(0.0);
                let label = format!("#{} {} ({:.1}x{:.1} @ {:.1},{:.1})", i, path, w, h, x, y);
                images.push((label, path));
            }
        }

        // quest icons
        if let Some(quests) = qf.root.get("quests").and_then(|v| v.as_list()) {
            for q in quests {
                let icon = model::quest_icon(q);
                if !icon.is_empty() { icons.push(icon); }
                // also tasks/rewards may reference items that are useful as icon refs? keep to icons/images only.
            }
        }
        icons.sort();
        icons.dedup();

        let filter = self.quest_asset_filter.to_lowercase();
        let asset_roots = self.modpack.as_ref().map(|m| m.asset_roots.clone()).unwrap_or_default();

        egui::CollapsingHeader::new(format!("Chapter images / art ({})", images.len())).default_open(true).show(ui, |ui| {
            if images.is_empty() {
                ui.small("No chapter images[] on this file.");
            } else {
                egui::ScrollArea::vertical().id_salt("quest_images_assets").max_height(240.0).show(ui, |ui| {
                    for (img_idx, (label, path)) in images.iter().enumerate() {
                        if !filter.is_empty() && !label.to_lowercase().contains(&filter) { continue; }
                        let selected = self.selected_quest_image == Some(img_idx);
                        let frame = if selected { egui::Frame::group(ui.style()).stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(120,200,255))) } else { egui::Frame::group(ui.style()) };
                        frame.show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                if ui.small_button("Copy path").clicked() {
                                    ui.ctx().copy_text(path.clone());
                                    self.status = format!("Copied asset path: {}", path);
                                }
                                if ui.small_button(if selected { "Selected" } else { "Select on map" }).clicked() {
                                    self.selected_quest_image = Some(img_idx);
                                    self.selected_quest = None;
                                    self.status = format!("Selected chapter image #{}", img_idx);
                                }
                                ui.monospace(path);
                            });
                            if let Some(resolved) = resolve_asset_path(&asset_roots, path) {
                                ui.small(format!("File: {}", resolved.display()));
                                // show preview if image
                                let uri = format!("file://{}", resolved.display());
                                let img = egui::Image::new(uri).max_size(egui::vec2(320.0, 180.0));
                                ui.add(img);
                            } else {
                                ui.small(egui::RichText::new("File not found in known asset roots (kubejs/assets, kubegroovy/assets, config/ftbquests/assets, resourcepacks).").weak());
                            }
                            ui.small(label);
                        });
                    }
                });
            }
        });

        egui::CollapsingHeader::new(format!("Icon references ({})", icons.len())).default_open(false).show(ui, |ui| {
            if icons.is_empty() {
                ui.small("No icon references found.");
            } else {
                egui::ScrollArea::vertical().id_salt("quest_icon_refs").max_height(180.0).show(ui, |ui| {
                    for icon in &icons {
                        if !filter.is_empty() && !icon.to_lowercase().contains(&filter) { continue; }
                        ui.horizontal(|ui| {
                            if ui.small_button("Copy").clicked() { ui.ctx().copy_text(icon.clone()); }
                            if let Some(icon_path) = resolve_item_icon_path_cached(&mut self.icon_texture_cache, &asset_roots, icon) {
                                let uri = format!("file://{}", icon_path.display());
                                ui.add(egui::Image::new(uri).fit_to_exact_size(egui::vec2(18.0,18.0)));
                            }
                            ui.monospace(icon);
                        });
                    }
                });
            }
            ui.small("Note: item icons usually come from mod assets/jars; chapter art images are the file-backed assets shown above.");
        });

        if !asset_roots.is_empty() {
            ui.small(format!("Asset roots: {}", asset_roots.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(" | ")));
        }
    }

    fn quest_map_ui(&mut self, ui: &mut egui::Ui, quests: &[crate::quests::model::QuestSummary], map_images: &[QuestMapImage], asset_roots: &[PathBuf]) -> Option<usize> {
        let id = ui.id().with("quest_map_state");
        #[derive(Clone, Copy)]
        struct MapState { pan: egui::Vec2, zoom: f32, height: f32 }
        impl Default for MapState { fn default() -> Self { Self { pan: egui::Vec2::ZERO, zoom: 28.0, height: 320.0 } } }
        let mut state = ui.ctx().data_mut(|d| d.get_temp::<MapState>(id)).unwrap_or_default();

        ui.horizontal(|ui| {
            ui.label("Map height");
            ui.add(egui::DragValue::new(&mut state.height).range(120.0..=1200.0).speed(1.0));
            if ui.small_button("Reset view").clicked() { state.pan = egui::Vec2::ZERO; state.zoom = 28.0; }
        });

        let desired = egui::vec2(ui.available_width().max(200.0), state.height.clamp(120.0, 1200.0));
        let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4.0, egui::Color32::from_rgb(20, 24, 30));
        painter.rect_stroke(rect, 4.0, egui::Stroke::new(1.0, egui::Color32::from_gray(70)), egui::StrokeKind::Inside);

        if resp.dragged() { state.pan += resp.drag_delta(); }
        if resp.hovered() {
            let scroll = ui.ctx().input(|i| i.raw_scroll_delta.y);
            if scroll != 0.0 {
                let factor = (1.0 + scroll * 0.002).clamp(0.8, 1.25);
                state.zoom = (state.zoom * factor).clamp(8.0, 120.0);
            }
        }
        ui.ctx().data_mut(|d| d.insert_temp(id, state));

        let center = rect.center() + state.pan;
        let to_screen = |x: f64, y: f64| -> egui::Pos2 {
            egui::pos2(center.x + (x as f32) * state.zoom, center.y + (y as f32) * state.zoom)
        };

        // grid/axes around 0,0
        let grid_color = egui::Color32::from_gray(45);
        let axis_color = egui::Color32::from_rgb(110, 140, 110);
        let step = 1.0f64;
        let min_x = ((rect.min.x - center.x) / state.zoom) as f64 - 1.0;
        let max_x = ((rect.max.x - center.x) / state.zoom) as f64 + 1.0;
        let min_y = ((rect.min.y - center.y) / state.zoom) as f64 - 1.0;
        let max_y = ((rect.max.y - center.y) / state.zoom) as f64 + 1.0;
        let mut gx = (min_x / step).floor() * step;
        while gx <= max_x {
            let p = to_screen(gx, 0.0).x;
            let color = if gx.abs() < 0.001 { axis_color } else { grid_color };
            painter.line_segment([egui::pos2(p, rect.min.y), egui::pos2(p, rect.max.y)], egui::Stroke::new(1.0, color));
            gx += step;
        }
        let mut gy = (min_y / step).floor() * step;
        while gy <= max_y {
            let p = to_screen(0.0, gy).y;
            let color = if gy.abs() < 0.001 { axis_color } else { grid_color };
            painter.line_segment([egui::pos2(rect.min.x, p), egui::pos2(rect.max.x, p)], egui::Stroke::new(1.0, color));
            gy += step;
        }
        painter.text(to_screen(0.0, 0.0) + egui::vec2(4.0, 4.0), egui::Align2::LEFT_TOP, "0,0", egui::FontId::proportional(10.0), egui::Color32::from_gray(160));

        let prev_clip = ui.clip_rect();
        ui.set_clip_rect(rect);

        // chapter art images (FTBQuests images[]). Coordinates/sizes are in quest-space units (1.0 = 1 grid).
        for img in map_images.iter() {
            let Some(resolved) = resolve_asset_path(asset_roots, &img.path) else { continue; };
            let center_pt = to_screen(img.x, img.y);
            let size = egui::vec2((img.w as f32) * state.zoom, (img.h as f32) * state.zoom);
            if size.x.abs() < 1.0 || size.y.abs() < 1.0 { continue; }
            let img_rect = egui::Rect::from_center_size(center_pt, size);
            if !img_rect.intersects(rect) { continue; }
            let selected_img = self.selected_quest_image == Some(img.index);
            // Only draw unrotated images for now; rotated images are listed in the assets panel.
            if img.rotation.abs() < 0.001 {
                let uri = format!("file://{}", resolved.display());
                egui::Image::new(uri)
                    .fit_to_exact_size(img_rect.size())
                    .paint_at(ui, img_rect);
            } else {
                painter.rect_stroke(img_rect, 2.0, egui::Stroke::new(1.0, egui::Color32::from_rgb(140, 120, 90)), egui::StrokeKind::Inside);
                painter.text(img_rect.min + egui::vec2(4.0,4.0), egui::Align2::LEFT_TOP, format!("rotated image: {}", img.path), egui::FontId::proportional(10.0), egui::Color32::from_gray(200));
            }
            if selected_img {
                painter.rect_stroke(img_rect, 0.0, egui::Stroke::new(2.0, egui::Color32::from_rgb(120, 200, 255)), egui::StrokeKind::Inside);
            }
        }

        // dependency lines
        let mut by_id: std::collections::HashMap<&str, (f64,f64)> = std::collections::HashMap::new();
        for q in quests { if !q.id.is_empty() { by_id.insert(q.id.as_str(), (q.x, q.y)); } }
        for q in quests {
            let a = to_screen(q.x, q.y);
            for dep in &q.dependencies {
                if let Some((dx,dy)) = by_id.get(dep.as_str()) {
                    let b = to_screen(*dx, *dy);
                    painter.line_segment([b, a], egui::Stroke::new(1.0, egui::Color32::from_rgb(90, 110, 140)));
                }
            }
        }

        // nodes (drawn over art)
        let mut clicked: Option<usize> = None;
        let mut clicked_image: Option<usize> = None;
        let pointer = resp.interact_pointer_pos();
        for q in quests {
            let pos = to_screen(q.x, q.y);
            if !rect.expand(10.0).contains(pos) { continue; }
            let selected = self.selected_quest == Some(q.index);
            let stroke = if selected { egui::Color32::WHITE } else { egui::Color32::from_gray(170) };
            let node_rect = egui::Rect::from_center_size(pos, egui::vec2(24.0, 24.0));
            let mut drew_icon = false;
            if !q.icon.is_empty() {
                if let Some(icon_path) = resolve_item_icon_path_cached(&mut self.icon_texture_cache, asset_roots, &q.icon) {
                    let uri = format!("file://{}", icon_path.display());
                    egui::Image::new(uri)
                        .fit_to_exact_size(node_rect.shrink(2.0).size())
                        .paint_at(ui, node_rect.shrink(2.0));
                    painter.rect_stroke(node_rect, 2.0, egui::Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
                    drew_icon = true;
                } else if self.icon_jobs_queued.contains(&q.icon) {
                    // Still resolving from mod jars/assets: show question mark until the real icon loads.
                    painter.rect_filled(node_rect, 3.0, egui::Color32::from_rgb(60, 52, 72));
                    painter.rect_stroke(node_rect, 3.0, egui::Stroke::new(1.0, if selected { egui::Color32::WHITE } else { egui::Color32::from_rgb(170, 150, 200) }), egui::StrokeKind::Inside);
                    painter.text(node_rect.center(), egui::Align2::CENTER_CENTER, "?", egui::FontId::proportional(16.0), egui::Color32::from_rgb(210, 190, 240));
                    drew_icon = true;
                } else {
                    // Missing icon: purple question-mark box (FTBQuests-style fallback) only after lookup finished.
                    painter.rect_filled(node_rect, 3.0, egui::Color32::from_rgb(74, 32, 96));
                    painter.rect_stroke(node_rect, 3.0, egui::Stroke::new(1.0, if selected { egui::Color32::WHITE } else { egui::Color32::from_rgb(170, 90, 200) }), egui::StrokeKind::Inside);
                    painter.text(node_rect.center(), egui::Align2::CENTER_CENTER, "?", egui::FontId::proportional(16.0), egui::Color32::from_rgb(220, 160, 255));
                    drew_icon = true;
                }
            }
            if !drew_icon {
                // No icon id at all: show neutral placeholder.
                painter.rect_filled(node_rect, 3.0, egui::Color32::from_rgb(55, 60, 68));
                painter.rect_stroke(node_rect, 3.0, egui::Stroke::new(1.0, if selected { egui::Color32::WHITE } else { egui::Color32::from_gray(140) }), egui::StrokeKind::Inside);
                painter.text(node_rect.center(), egui::Align2::CENTER_CENTER, "•", egui::FontId::proportional(14.0), egui::Color32::from_gray(210));
            }
            if let Some(pp) = pointer {
                if resp.clicked() && node_rect.expand(2.0).contains(pp) {
                    clicked = Some(q.index);
                }
            }
            if selected {
                let name = if q.title.is_empty() { q.id.as_str() } else { q.title.as_str() };
                painter.text(pos + egui::vec2(14.0, -12.0), egui::Align2::LEFT_BOTTOM, name, egui::FontId::proportional(11.0), egui::Color32::from_gray(230));
            }
        }

        // image click selection (only if no quest node was clicked)
        if clicked.is_none() {
            if let Some(pp) = pointer {
                if resp.clicked() {
                    for img in map_images.iter().rev() {
                        let center_pt = to_screen(img.x, img.y);
                        let size = egui::vec2((img.w as f32) * state.zoom, (img.h as f32) * state.zoom);
                        let img_rect = egui::Rect::from_center_size(center_pt, size);
                        if img_rect.contains(pp) {
                            clicked_image = Some(img.index);
                            break;
                        }
                    }
                }
            }
        }

        ui.set_clip_rect(prev_clip);

        if let Some(idx) = clicked_image {
            self.selected_quest_image = Some(idx);
            self.selected_quest = None;
            self.selected_task = None;
            self.selected_reward = None;
            self.status = format!("Selected chapter image #{}", idx);
        } else if clicked.is_some() {
            self.selected_quest_image = None;
        }

        clicked
    }

    fn ui_mods(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.heading("Mods / Icon Sources");
            ui.label(format!("{} modlist entries | {} jar files scanned | {} indexed", self.mod_entries.len(), self.jar_mods.len(), self.mod_index.mods.len()));
            if ui.button("Reload modlist/jars").clicked() {
                if let Some(mp) = self.modpack.clone() {
                    self.mod_entries.clear();
                    self.jar_mods.clear();
                    if let Some(html) = &mp.modlist_html { if let Ok(v) = parse_modlist_html(html) { self.mod_entries = v; } }
                    if let Some(mods_dir) = &mp.mods_dir { if let Ok(v) = scan_mods_dir(mods_dir) { self.jar_mods = v; } }
                    self.mod_index = ModIndex::build(&self.mod_entries, &self.jar_mods, mp.kubejs.as_deref());
                    self.enrich_mod_index_from_cache(false);
                    self.status = "Reloaded mods/jars.".into();
                }
            }
            if ui.button("Scan jars now (cache)").clicked() {
                self.enrich_mod_index_from_cache(true);
                self.status = self.mod_scan_status.clone();
            }
            ui.checkbox(&mut self.show_jars, "Show jars table");
        });
        if !self.mod_scan_status.is_empty() {
            ui.small(&self.mod_scan_status);
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label("Filter:");
            ui.text_edit_singleline(&mut self.mod_filter);
            ui.separator();
            ui.label("Sort:");
            egui::ComboBox::from_id_salt("mods_sort").selected_text(self.mod_sort.label()).show_ui(ui, |ui| {
                for opt in [ModSort::Name, ModSort::Id, ModSort::Source, ModSort::Items, ModSort::Blocks, ModSort::Fluids, ModSort::Textures, ModSort::Version] {
                    ui.selectable_value(&mut self.mod_sort, opt, opt.label());
                }
            });
            let dir_label = if self.mod_sort_desc { "Desc" } else { "Asc" };
            if ui.button(dir_label).clicked() { self.mod_sort_desc = !self.mod_sort_desc; }
        });
        ui.separator();

        let filter = self.mod_filter.clone();
        let mut open_mod: Option<String> = None;
        let mut open_items: Option<String> = None;

        egui::ScrollArea::vertical().auto_shrink([false,false]).show(ui, |ui| {
            if !self.show_jars {
                if !self.ui.mods_browser {
                    ui.label("Mods table hidden.");
                } else {
                ui.label("Mod index (merged from modlist.html + jar metadata). Click a row's Details to inspect items/blocks/fluids/textures.");
                ui.add_space(4.0);
                egui::Grid::new("mods_grid").striped(true).min_col_width(60.0).show(ui, |ui| {
                    ui.strong("Name"); ui.strong("Mod ID / Slug"); ui.strong("Source"); ui.strong("Items"); ui.strong("Blocks"); ui.strong("Fluids"); ui.strong("Textures"); ui.strong("Version"); ui.strong("Actions"); ui.end_row();
                    for m in self.mod_index.mods_sorted(&filter, self.mod_sort, self.mod_sort_desc) {
                        ui.label(&m.name);
                        ui.monospace(&m.mod_id);
                        ui.label(format!("{:?}", m.source));
                        ui.label(m.item_count.to_string());
                        ui.label(m.block_count.to_string());
                        ui.label(m.fluid_count.to_string());
                        ui.label(m.texture_count.to_string());
                        ui.label(m.version.as_deref().unwrap_or("-"));
                        ui.horizontal(|ui| {
                            if ui.small_button("Details").clicked() { open_mod = Some(m.mod_id.clone()); }
                            if ui.small_button("Open items").clicked() { open_items = Some(m.mod_id.clone()); }
                            if let Some(url) = &m.url {
                                if ui.small_button("URL").clicked() { let _ = open::that(url); }
                            }
                        });
                        ui.end_row();
                    }
                });
                }
            } else {
                if !self.ui.mods_jars {
                    ui.label("Jar details hidden.");
                } else {
                ui.label("Scanned jar metadata (from mods/*.jar) — mod IDs help map items/icons to mods:");
                ui.add_space(4.0);
                egui::Grid::new("jars_grid").striped(true).min_col_width(60.0).show(ui, |ui| {
                    ui.strong("Mod ID"); ui.strong("Name"); ui.strong("Version"); ui.strong("Jar"); ui.strong("Icon"); ui.end_row();
                    for j in &self.jar_mods {
                        let name = j.name.as_deref().unwrap_or("-");
                        let mid = j.mod_id.as_deref().unwrap_or("-");
                        let hay = format!("{} {} {}", name, mid, j.jar_path.file_name().and_then(|s| s.to_str()).unwrap_or("")).to_lowercase();
                        if !filter.is_empty() && !hay.to_lowercase().contains(&filter.to_lowercase()) { continue; }
                        ui.monospace(mid);
                        ui.label(name);
                        ui.label(j.version.as_deref().unwrap_or("-"));
                        ui.label(j.jar_path.file_name().and_then(|s| s.to_str()).unwrap_or("-"));
                        ui.label(j.icon_path.as_deref().unwrap_or("-"));
                        ui.end_row();
                    }
                });
                }
            }
        });

        if let Some(mod_id) = open_items {
            self.selected_mod_id = Some(mod_id.clone());
            self.selected_mod_namespace = Some(mod_id.clone());
            self.item_filter.clear();
            self.tab = Tab::Items;
        }
        if let Some(mod_id) = open_mod {
            self.mod_detail_id = Some(mod_id.clone());
            self.selected_mod_id = Some(mod_id);
            self.mod_detail_tab = "items".into();
            self.mod_detail_filter.clear();
        }

        self.ui_mod_detail_window(ui);
    }

    fn ui_mod_detail_window(&mut self, ui: &mut egui::Ui) {
        let Some(mod_id) = self.mod_detail_id.clone() else { return; };
        let mut open = true;
        let mut jump_to_items = false;
        let mut close = false;
        let record = self.mod_index.mods.iter().find(|m| m.mod_id == mod_id).cloned();
        let Some(rec) = record else { self.mod_detail_id = None; return; };

        let ids = self.mod_index.items_for_mod(&mod_id);
        let filter = self.mod_detail_filter.to_lowercase();
        let mut items: Vec<String> = Vec::new();
        let mut blocks: Vec<String> = Vec::new();
        let mut fluids: Vec<String> = Vec::new();
        for id in &ids {
            let hay = id.to_lowercase();
            if !filter.is_empty() && !hay.contains(&filter) {
                continue;
            }
            let kind = crate::modpack::index::classify_asset_kind(id);
            // also treat texture paths under block/ as block-like in counts already; keep simple split
            let is_block = kind == "block" || self.mod_index.item_assets.get(id).map(|paths| paths.iter().any(|p| p.to_string_lossy().replace('\\', "/").contains("/textures/block/"))).unwrap_or(false);
            let is_fluid = kind == "fluid";
            if is_fluid { fluids.push(id.clone()); }
            else if is_block { blocks.push(id.clone()); }
            else { items.push(id.clone()); }
        }

        egui::Window::new(format!("Mod details: {}", rec.name))
            .open(&mut open)
            .resizable(true)
            .default_width(760.0)
            .default_height(520.0)
            .show(ui.ctx(), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(&rec.name).strong());
                    ui.monospace(&rec.mod_id);
                    ui.label(format!("source: {:?}", rec.source));
                    if let Some(v) = &rec.version { ui.label(format!("version: {}", v)); }
                });
                if let Some(url) = &rec.url {
                    ui.horizontal(|ui| {
                        ui.label("URL:");
                        if ui.link(url).clicked() { let _ = open::that(url); }
                    });
                }
                ui.small(format!("Indexed IDs: {} total ({} item, {} block, {} fluid, {} texture files)", ids.len(), rec.item_count, rec.block_count, rec.fluid_count, rec.texture_count));
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.label("Filter:");
                    ui.text_edit_singleline(&mut self.mod_detail_filter);
                    ui.separator();
                    ui.selectable_value(&mut self.mod_detail_tab, "items".to_string(), format!("Items ({})", items.len()));
                    ui.selectable_value(&mut self.mod_detail_tab, "blocks".to_string(), format!("Blocks ({})", blocks.len()));
                    ui.selectable_value(&mut self.mod_detail_tab, "fluids".to_string(), format!("Fluids ({})", fluids.len()));
                    ui.selectable_value(&mut self.mod_detail_tab, "textures".to_string(), "Textures");
                    if ui.button("Open in Items tab").clicked() { jump_to_items = true; }
                    if ui.button("Force rescan this mod").clicked() { self.force_rescan_selected_mod(); }
                    if ui.button("Close").clicked() { close = true; }
                });
                if !self.mod_scan_status.is_empty() {
                    ui.small(&self.mod_scan_status);
                }
                ui.separator();

                match self.mod_detail_tab.as_str() {
                    "blocks" => Self::render_mod_id_list(ui, &blocks, "mod_detail_blocks"),
                    "fluids" => Self::render_mod_id_list(ui, &fluids, "mod_detail_fluids"),
                    "textures" => {
                        let mut tex_ids: Vec<String> = ids.iter().filter(|id| self.mod_index.item_assets.get(*id).map(|v| !v.is_empty()).unwrap_or(false)).cloned().collect();
                        if !filter.is_empty() { tex_ids.retain(|id| id.to_lowercase().contains(&filter)); }
                        egui::ScrollArea::vertical().id_salt("mod_detail_textures").auto_shrink([false,false]).show(ui, |ui| {
                            if tex_ids.is_empty() {
                                ui.label("No textures/assets indexed for this mod/namespace.");
                            } else {
                                for id in tex_ids {
                                    ui.collapsing(&id, |ui| {
                                        if let Some(paths) = self.mod_index.item_assets.get(&id) {
                                            for p in paths {
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.monospace(p.display().to_string());
                                                    if ui.small_button("Open location").clicked() { open_file_location(p); }
                                                });
                                            }
                                        }
                                    });
                                }
                            }
                        });
                    }
                    _ => Self::render_mod_id_list(ui, &items, "mod_detail_items"),
                }
            });

        if jump_to_items {
            self.selected_mod_id = Some(mod_id.clone());
            self.selected_mod_namespace = Some(mod_id.clone());
            self.item_filter.clear();
            self.tab = Tab::Items;
        }
        if close || !open {
            self.mod_detail_id = None;
        }
    }

    fn render_mod_id_list(ui: &mut egui::Ui, ids: &[String], salt: &str) {
        egui::ScrollArea::vertical().id_salt(salt).auto_shrink([false,false]).show(ui, |ui| {
            if ids.is_empty() {
                ui.label("No entries (or filtered out).");
                return;
            }
            for id in ids {
                ui.horizontal(|ui| {
                    ui.monospace(id);
                    if ui.small_button("Copy").clicked() { ui.ctx().copy_text(id.clone()); }
                });
            }
        });
    }

    fn ui_items(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.heading("Items / Groups");
            let total_items: usize = self.mod_index.items_by_mod.values().map(|s| s.len()).sum();
            ui.label(format!("{} mods/namespaces, {} item IDs discovered from kubejs assets/scripts", self.mod_index.mods.len(), total_items));
            ui.checkbox(&mut self.group_by_namespace, "Group by namespace");
        });
        ui.separator();

        let mut mod_ids: Vec<String> = self.mod_index.items_by_mod.keys().cloned().collect();
        mod_ids.sort();

        egui::SidePanel::left("items_groups").resizable(true).default_width(260.0).width_range(60.0..=1600.0).show_inside(ui, |ui| {
            ui.label("Mod / namespace groups");
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink([false,false]).show(ui, |ui| {
                let mut all_selected = self.selected_mod_id.is_none();
                if ui.selectable_label(all_selected, format!("All ({})", mod_ids.len())).clicked() {
                    self.selected_mod_id = None;
                    self.selected_mod_namespace = None;
                }
                for ns in &mod_ids {
                    let count = self.mod_index.items_by_mod.get(ns).map(|s| s.len()).unwrap_or(0);
                    let label = if let Some(rec) = self.mod_index.by_mod_id.get(&ns.to_lowercase()).and_then(|i| self.mod_index.mods.get(*i)) {
                        format!("{}  [{}] ({})", rec.name, ns, count)
                    } else {
                        format!("{} ({})", ns, count)
                    };
                    let selected = self.selected_mod_id.as_deref() == Some(ns.as_str()) || self.selected_mod_namespace.as_deref() == Some(ns.as_str());
                    if ui.selectable_label(selected, label).clicked() {
                        self.selected_mod_id = Some(ns.clone());
                        self.selected_mod_namespace = Some(ns.clone());
                    }
                }
            });
        });

        egui::CentralPanel::default().show_inside(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Search (JEI-style):");
                let search_resp = ui.add(egui::TextEdit::singleline(&mut self.item_filter).desired_width(320.0).hint_text("@mod  $tag/name  item_id  or plain text"));
                if ui.small_button("x").clicked() { self.item_filter.clear(); }
                if let Some(sel) = &self.selected_mod_id {
                    ui.separator();
                    ui.label(format!("Group: {}", sel));
                    if ui.button("Clear group").clicked() { self.selected_mod_id = None; self.selected_mod_namespace = None; }
                }
                ui.separator();
                ui.label("Scale");
                ui.add(egui::Slider::new(&mut self.item_grid_scale, 0.75..=1.6).show_value(false));
            });
            ui.small("Search filters the grid live (name, namespace/id). Use the left group list to narrow by mod/namespace.");
            ui.separator();

            let filter = self.item_filter.trim().to_lowercase();
            let selected_ns = self.selected_mod_namespace.as_ref().or(self.selected_mod_id.as_ref()).cloned();
            let show_mods: Vec<String> = if let Some(sel) = &selected_ns {
                vec![sel.clone()]
            } else {
                mod_ids.clone()
            };

            let total_mod_items: usize = self.mod_index.items_by_mod.values().map(|s| s.len()).sum();
            let cache_key = format!("v2\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}", filter, selected_ns.as_deref().unwrap_or(""), self.mod_index.mods.len(), total_mod_items);
            if cache_key != self.items_cache_key {
                let mut items_flat: Vec<(String, String, String)> = Vec::new(); // (id, name, ns)
                let (mode, needle) = if let Some(rest) = filter.strip_prefix('@') { ("ns", rest.trim().to_string()) }
                    else if let Some(rest) = filter.strip_prefix('$') { ("name", rest.trim().to_string()) }
                    else { ("any", filter.clone()) };
                let needle = needle.trim().to_string();

                fn humanize_item_name(id: &str) -> String {
                    let tail = id.split(':').nth(1).unwrap_or(id);
                    let tail = tail.rsplit('/').next().unwrap_or(tail);
                    tail.split(['_', '-', '.'])
                        .filter(|p| !p.is_empty())
                        .map(|p| {
                            let mut chars = p.chars();
                            match chars.next() {
                                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str().replace('_', " ")),
                                None => String::new(),
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(" ")
                }
                fn ns_sort_key(ns: &str) -> (u8, String) {
                    let l = ns.to_lowercase();
                    let rank = if l == "minecraft" { 0 } else { 1 };
                    (rank, l)
                }
                fn is_registry_like_id(id: &str) -> bool {
                    // Real item/block/fluid ids are namespace:path (no slashes). Nested model/texture paths contain '/'.
                    let Some((ns, path)) = id.split_once(':') else { return false; };
                    !ns.is_empty() && !path.is_empty() && !path.contains('/') && !path.contains('\\')
                }
                fn kind_rank(id: &str) -> u8 {
                    let l = id.to_lowercase();
                    if l.contains("fluid") || (l.contains("bucket") && (l.contains("molten") || l.contains("fluid"))) { 2 }
                    else { 0 } // items/blocks together; texture/model can't distinguish perfectly here
                }

                // collect namespaces in desired order (vanilla first, then mods)
                let mut ns_order: Vec<String> = show_mods.clone();
                ns_order.sort_by(|a, b| ns_sort_key(a).cmp(&ns_sort_key(b)).then(a.to_lowercase().cmp(&b.to_lowercase())));
                // if "All" view (no selected ns), keep vanilla-first ordering; selected ns is already single
                for ns in &ns_order {
                    let mut items = self.mod_index.items_for_mod(ns);
                    // Hide internal model/texture path IDs from the JEI grid (they cause weird duplicates/gaps).
                    items.retain(|id| is_registry_like_id(id));
                    if !needle.is_empty() {
                        let ns_l = ns.to_lowercase();
                        items.retain(|id| {
                            let name_l = self.mod_index.item_names.get(id).map(|s| s.to_lowercase()).unwrap_or_default();
                            let idl = id.to_lowercase();
                            match mode {
                                "ns" => ns_l.contains(&needle) || idl.starts_with(&format!("{}:", needle)) || idl.contains(&needle),
                                "name" => name_l.contains(&needle),
                                _ => idl.contains(&needle) || name_l.contains(&needle) || ns_l.contains(&needle),
                            }
                        });
                    }
                    let mut rows: Vec<(String, String, String)> = items.into_iter().map(|id| {
                        let name = self.mod_index.item_names.get(&id).cloned().unwrap_or_else(|| humanize_item_name(&id));
                        (id, name, ns.clone())
                    }).collect();
                    // Collapse stage/age variants to final stage only (e.g. crop_stage_0..3 -> crop_stage_3)
                    let mut stage_best: std::collections::BTreeMap<String, (i32, (String, String, String))> = std::collections::BTreeMap::new();
                    let mut non_stage: Vec<(String, String, String)> = Vec::new();
                    for row in rows {
                        let (base, stage) = stage_base_id(&row.0);
                        if let Some(n) = stage {
                            match stage_best.get(&base) {
                                Some((cur, _)) if *cur >= n => {}
                                _ => { stage_best.insert(base, (n, row)); }
                            }
                        } else {
                            non_stage.push(row);
                        }
                    }
                    rows = non_stage;
                    rows.extend(stage_best.into_values().map(|(_, r)| r));
                    rows.sort_by(|a, b| {
                        kind_rank(&a.0).cmp(&kind_rank(&b.0))
                            .then(a.1.to_lowercase().cmp(&b.1.to_lowercase()))
                            .then(a.0.to_lowercase().cmp(&b.0.to_lowercase()))
                    });
                    items_flat.extend(rows);
                    if items_flat.len() >= 4000 { items_flat.truncate(4000); break; } // hard cap for UI responsiveness
                }
                self.items_cache = items_flat;
                self.items_cache_key = cache_key;
            }
            let items_flat = &self.items_cache;

            let total = items_flat.len();
            ui.horizontal(|ui| {
                ui.small(format!("{} item(s) shown{}", total, if total >= 5000 { " (capped)" } else { "" }));
            });
            ui.add_space(4.0);

            let asset_roots = self.modpack.as_ref().map(|m| m.asset_roots.clone()).unwrap_or_default();
            let avail = (ui.available_width() - 20.0).max(120.0); // reserve scrollbar gutter
            let target_cell = (150.0 * self.item_grid_scale).clamp(128.0, 210.0);
            let gap = 12.0f32;
            let mut cols = (((avail + gap) / (target_cell + gap)).floor() as usize).max(1);
            // Fill width by distributing extra space into cell width.
            let mut cell_w = ((avail - ((cols.saturating_sub(1)) as f32 * gap)) / cols as f32).max(110.0);
            if cols > 1 && (cols as f32 * cell_w + (cols - 1) as f32 * gap) > avail + 0.5 {
                cols -= 1;
                cell_w = ((avail - ((cols.saturating_sub(1)) as f32 * gap)) / cols as f32).max(110.0);
            }
            let icon_sz = (cell_w * 0.40).clamp(40.0, 72.0);

            if total == 0 {
                ui.label("No items match. Try a different search, clear the group, or rescan mod assets.");
            } else {
                let row_h = (icon_sz + 78.0).max(136.0); // taller rows so names are readable
                let total_rows = (total + cols - 1) / cols;
                egui::ScrollArea::vertical().id_salt("items_jei_grid_scroll").auto_shrink([false, false]).show_rows(ui, row_h, total_rows, |ui, row_range| {
                    for row in row_range {
                        let start = row * cols;
                        let end = (start + cols).min(total);
                        let row_width = cols as f32 * cell_w + (cols.saturating_sub(1)) as f32 * gap;
                        let (row_rect, _) = ui.allocate_exact_size(egui::vec2(row_width.max(avail), row_h), egui::Sense::hover());
                        for idx in start..end {
                            let col = idx - start;
                            let x = row_rect.left() + col as f32 * (cell_w + gap);
                            let slot_rect = egui::Rect::from_min_size(egui::pos2(x, row_rect.top()), egui::vec2(cell_w, row_h - 6.0));
                            let slot_resp = ui.interact(slot_rect, ui.id().with(("jei_slot", row, col, idx)), egui::Sense::click());

                            let (id, name, ns_name) = &items_flat[idx];
                            let show_name = if name.is_empty() {
                                let tail = id.split(':').nth(1).unwrap_or(id);
                                tail.rsplit('/').next().unwrap_or(tail).replace('_', " ")
                            } else { name.clone() };
                            let tooltip = if name.is_empty() { format!("{}\n[{}]", id, ns_name) } else { format!("{}\n{}\n[{}]", name, id, ns_name) };

                            let painter = ui.painter_at(slot_rect);
                            let bg = if slot_resp.hovered() { egui::Color32::from_rgb(55, 60, 72) } else { egui::Color32::from_rgb(38, 42, 50) };
                            let border = if slot_resp.hovered() { egui::Color32::from_rgb(120, 170, 255) } else { egui::Color32::from_rgb(70, 76, 88) };
                            painter.rect_filled(slot_rect, 4.0, bg);
                            painter.rect_stroke(slot_rect, 4.0, egui::Stroke::new(1.0, border), egui::StrokeKind::Inside);

                            // icon area
                            let icon_rect = egui::Rect::from_center_size(
                                egui::pos2(slot_rect.center().x, slot_rect.top() + 12.0 + icon_sz * 0.5),
                                egui::vec2(icon_sz, icon_sz),
                            );
                            painter.rect_filled(icon_rect.expand(3.0), 3.0, egui::Color32::from_rgb(28, 31, 38));

                            let mut drew = false;
                            if let Some(cached) = self.icon_texture_cache.get(id).cloned() {
                                if let Some(icon_path) = cached {
                                    let uri = format!("file://{}", icon_path.display());
                                    let img = egui::Image::new(uri).texture_options(egui::TextureOptions::NEAREST).fit_to_exact_size(egui::vec2(icon_sz, icon_sz));
                                    ui.put(icon_rect, img);
                                    drew = true;
                                }
                            } else if let Some(paths) = self.mod_index.item_assets.get(id) {
                                if let Some(p) = pick_best_item_texture(paths, id).or_else(|| paths.first().cloned()) {
                                    self.icon_texture_cache.insert(id.clone(), Some(p.clone()));
                                    let uri = format!("file://{}", p.display());
                                    let img = egui::Image::new(uri).texture_options(egui::TextureOptions::NEAREST).fit_to_exact_size(egui::vec2(icon_sz, icon_sz));
                                    ui.put(icon_rect, img);
                                    drew = true;
                                } else {
                                    self.icon_texture_cache.insert(id.clone(), None);
                                }
                            } else {
                                self.icon_texture_cache.insert(id.clone(), None);
                            }
                            if !drew {
                                draw_missing_mc_texture(ui.painter(), icon_rect);
                            }

                            // label (wrapped/clipped inside slot; max ~2 lines)
                            let label_rect = egui::Rect::from_min_max(
                                egui::pos2(slot_rect.left() + 6.0, icon_rect.bottom() + 8.0),
                                egui::pos2(slot_rect.right() - 6.0, slot_rect.bottom() - 6.0),
                            );
                            let font = egui::FontId::proportional(12.5);
                            let color = egui::Color32::from_rgb(230, 233, 240);
                            let wrap_width = label_rect.width().max(10.0);
                            let galley = ui.painter().layout(show_name.clone(), font.clone(), color, wrap_width);
                            let max_h = label_rect.height().min(38.0);
                            let draw_rect = egui::Rect::from_min_max(label_rect.min, egui::pos2(label_rect.max.x, label_rect.min.y + max_h));
                            ui.painter().with_clip_rect(draw_rect).galley(label_rect.min, galley, color);

                            if slot_resp.clicked() {
                                self.selected_item_popup = Some(id.clone());
                            }
                            slot_resp.on_hover_text(tooltip);
                        }
                    }
                });
            }

            // Item details popup
            if let Some(item_id) = self.selected_item_popup.clone() {
                let mut open = true;
                let name = self.mod_index.item_names.get(&item_id).cloned().unwrap_or_else(|| {
                    item_id.split(':').nth(1).unwrap_or(&item_id).replace('_', " ")
                });
                let ns = item_id.split(':').next().unwrap_or("").to_string();
                let textures = self.mod_index.item_assets.get(&item_id).cloned().unwrap_or_default();
                let mut tags: Vec<String> = Vec::new(); // placeholder until tag index exists
                egui::Window::new("Item details")
                    .open(&mut open)
                    .resizable(true)
                    .default_width(560.0)
                    .show(ui.ctx(), |ui| {
                        ui.horizontal(|ui| {
                            ui.strong("Name:");
                            ui.label(&name);
                            if ui.small_button("Copy").clicked() { ui.ctx().copy_text(name.clone()); }
                        });
                        ui.horizontal_wrapped(|ui| {
                            ui.strong("ID:");
                            ui.monospace(&item_id);
                            if ui.small_button("Copy ID").clicked() { ui.ctx().copy_text(item_id.clone()); }
                        });
                        ui.horizontal_wrapped(|ui| {
                            ui.strong("Namespace:");
                            ui.monospace(&ns);
                            if !ns.is_empty() && ui.small_button("Copy namespace").clicked() { ui.ctx().copy_text(ns.clone()); }
                        });
                        let mod_name = self.mod_index.by_mod_id.get(&ns.to_lowercase())
                            .and_then(|i| self.mod_index.mods.get(*i))
                            .map(|m| m.name.clone())
                            .unwrap_or_else(|| ns.clone());
                        ui.horizontal_wrapped(|ui| {
                            ui.strong("Mod/Group:");
                            ui.label(mod_name);
                        });
                        ui.separator();
                        ui.label(egui::RichText::new("Texture paths").strong());
                        if textures.is_empty() {
                            ui.small("No indexed texture paths for this item. (Missing texture shown in grid.)");
                        } else {
                            egui::ScrollArea::vertical().id_salt("item_popup_textures").max_height(160.0).show(ui, |ui| {
                                for p in &textures {
                                    let s = p.display().to_string();
                                    ui.horizontal_wrapped(|ui| {
                                        ui.monospace(&s);
                                        if ui.small_button("Copy").clicked() { ui.ctx().copy_text(s.clone()); }
                                        if ui.small_button("Open location").clicked() { open_file_location(p); }
                                    });
                                }
                            });
                            if let Some(first) = textures.first() {
                                if ui.button("Copy first texture path").clicked() {
                                    ui.ctx().copy_text(first.display().to_string());
                                }
                            }
                        }
                        ui.separator();
                        ui.label(egui::RichText::new("Tags").strong());
                        if tags.is_empty() {
                            ui.small("No tag index for this item yet (scan support can be added).");
                        } else {
                            for t in &tags {
                                ui.horizontal(|ui| {
                                    ui.monospace(t);
                                    if ui.small_button("Copy").clicked() { ui.ctx().copy_text(t.clone()); }
                                });
                            }
                        }
                        ui.separator();
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Copy /give style id").clicked() {
                                ui.ctx().copy_text(item_id.clone());
                                self.status = format!("Copied item ID: {}", item_id);
                            }
                            if ui.button("Copy KubeJS string").clicked() {
                                ui.ctx().copy_text(format!("'{}'", item_id));
                                self.status = "Copied KubeJS item string.".into();
                            }
                        });
                    });
                if !open { self.selected_item_popup = None; }
            }
        });
    }
}

const SERVER_TEMPLATE: &str = r#"// __NAME__ - server script
ServerEvents.recipes((event) => {
  
});
"#;

const STARTUP_TEMPLATE: &str = r#"// __NAME__ - startup script
// Common startup events:
// StartupEvents.registry('item', event => { })
// StartupEvents.registry('block', event => { })
// StartupEvents.registry('fluid', event => { })
"#;

const STARTUP_ITEM_TEMPLATE: &str = r#"// __NAME__ - startup item registry
StartupEvents.registry('item', (event) => {
  // event.create('example_item').displayName('Example Item')
});
"#;

const STARTUP_BLOCK_TEMPLATE: &str = r#"// __NAME__ - startup block registry
StartupEvents.registry('block', (event) => {
  // event.create('example_block').displayName('Example Block')
});
"#;

const STARTUP_FLUID_TEMPLATE: &str = r#"// __NAME__ - startup fluid registry
StartupEvents.registry('fluid', (event) => {
  // event.create('example_fluid').displayName('Example Fluid')
});
"#;

const CLIENT_TEMPLATE: &str = r#"// __NAME__ - client script
ClientEvents.loggedIn((event) => {
  // client-side code here
});
"#;

const DATA_TEMPLATE: &str = r#"{
  "type": "minecraft:crafting_shapeless",
  "ingredients": [
    { "item": "minecraft:stone" }
  ],
  "result": { "item": "minecraft:cobblestone", "count": 1 }
}
"#;

const DATA_LOOT_TEMPLATE: &str = r#"{
  "type": "minecraft:block",
  "pools": [
    {
      "rolls": 1,
      "entries": [
        { "type": "minecraft:item", "name": "minecraft:stone" }
      ]
    }
  ]
}
"#;

const SNIPPET_RECIPE_EVENT: &str = r#"
ServerEvents.recipes((event) => {

});
"#;

const SNIPPET_SHAPED: &str = r#"
  event.shaped('modid:output', [
    'ABA',
    ' C ',
    'ABA'
  ], {
    A: 'modid:item_a',
    B: 'modid:item_b',
    C: 'modid:item_c'
  });
"#;

const SNIPPET_SHAPELESS: &str = r#"
  event.shapeless('modid:output', [
    'modid:input1',
    'modid:input2'
  ]);
"#;

const SNIPPET_SMELTING: &str = r#"
  event.smelting('modid:output', 'modid:input');
  // event.blasting('modid:output', 'modid:input');
"#;

const SNIPPET_REMOVE: &str = r#"
  // Remove by output
  event.remove({ output: 'modid:item' });
  // Remove by mod
  // event.remove({ mod: 'modid' });
"#;

const SNIPPET_STARTUP_ITEM: &str = r#"
StartupEvents.registry('item', (event) => {
  event.create('my_item').displayName('My Item');
});
"#;



fn resolve_item_icon_path(asset_roots: &[PathBuf], item: &str) -> Option<PathBuf> {
    // Best-effort for item ids like "mod:item" / "mod:item{...}" or texture paths.
    let s = item.trim();
    if s.is_empty() { return None; }
    // if it's already a texture/asset path (e.g. atm:textures/foo.png or foo.png) resolve as asset
    if s.contains('/') || s.ends_with(".png") {
        if let Some(p) = resolve_asset_path(asset_roots, s) { return Some(p); }
    }
    let base = s.split('{').next().unwrap_or(s).split('[').next().unwrap_or(s);
    let (ns, name) = if let Some((ns, rest)) = base.split_once(':') { (ns, rest) } else { ("minecraft", base) };
    let name = name.trim();
    if ns.is_empty() || name.is_empty() { return None; }
    // common locations
    let candidates = [
        (ns.to_string(), format!("textures/item/{}.png", name)),
        (ns.to_string(), format!("textures/block/{}.png", name)),
        (ns.to_string(), format!("textures/items/{}.png", name)),
        (ns.to_string(), format!("textures/blocks/{}.png", name)),
        (ns.to_string(), format!("textures/{}.png", name)),
    ];
    for root in asset_roots {
        for (cns, rel) in &candidates {
            let p = root.join(cns).join(rel);
            if p.exists() { return Some(p); }
            let p2 = root.join("assets").join(cns).join(rel);
            if p2.exists() { return Some(p2); }
        }
    }
    // last resort: shallow search in namespace textures dirs
    for root in asset_roots {
        for tex_dir in [
            root.join(ns).join("textures/item"),
            root.join(ns).join("textures/block"),
            root.join(ns).join("textures"),
            root.join("assets").join(ns).join("textures/item"),
            root.join("assets").join(ns).join("textures/block"),
        ] {
            let p = tex_dir.join(format!("{}.png", name));
            if p.exists() { return Some(p); }
        }
    }
    None
}

fn resolve_item_icon_path_cached(
    cache: &mut std::collections::HashMap<String, Option<PathBuf>>,
    asset_roots: &[PathBuf],
    item: &str,
) -> Option<PathBuf> {
    if let Some(v) = cache.get(item) {
        return v.clone();
    }
    // Fast path: asset roots, then on-disk extracted icon cache. No jar scanning here.
    let mut resolved = resolve_item_icon_path(asset_roots, item);
    if resolved.is_none() {
        resolved = resolve_item_icon_from_disk_cache(item);
    }
    if resolved.is_some() {
        cache.insert(item.to_string(), resolved.clone());
    }
    resolved
}

fn resolve_item_icon_from_disk_cache(item: &str) -> Option<PathBuf> {
    let s = item.trim();
    if s.is_empty() { return None; }
    let base = s.split('{').next().unwrap_or(s).split('[').next().unwrap_or(s);
    let (ns, name) = if let Some((ns, rest)) = base.split_once(':') { (ns, rest) } else { ("minecraft", base) };
    let name = name.trim();
    if ns.is_empty() || name.is_empty() { return None; }
    let cache_base = dirs_icon_cache_dir()?;
    let p = cache_base.join(ns).join(format!("{}.png", name));
    if p.exists() { return Some(p); }
    None
}

impl PackBenchApp {
    fn poll_icon_results(&mut self, ctx: &egui::Context) {
        let mut got_any = false;
        let mut done = false;
        if let Some(rx) = &self.icon_rx {
            while let Ok((key, val)) = rx.try_recv() {
                self.icon_texture_cache.insert(key.clone(), val);
                self.icon_jobs_queued.remove(&key);
                self.icon_loading_done += 1;
                got_any = true;
            }
            // if disconnected and nothing queued, we're done
            if self.icon_jobs_queued.is_empty() && self.icon_loading_total > 0 && self.icon_loading_done >= self.icon_loading_total {
                done = true;
            }
        }
        if got_any {
            ctx.request_repaint();
        }
        if self.icon_loading_total > 0 && (self.icon_loading_done < self.icon_loading_total) {
            // keep polling while background work is in flight
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        if done {
            self.icon_rx = None;
        }
    }

    fn kickoff_icon_preload(&mut self) {
        let (tx, rx) = std::sync::mpsc::channel::<(String, Option<PathBuf>)>();
        self.icon_rx = Some(rx);
        self.icon_jobs_queued.clear();
        self.icon_loading_done = 0;
        self.icon_loading_total = 0;

        let asset_roots = self.modpack.as_ref().map(|m| m.asset_roots.clone()).unwrap_or_default();
        let mods_dir = self.modpack.as_ref().and_then(|m| m.mods_dir.clone());
        let jar_mods: Vec<(PathBuf, Option<String>)> = self.jar_mods.iter().map(|j| (j.jar_path.clone(), j.mod_id.clone())).collect();

        // collect icon ids from quests
        let mut icons: Vec<String> = Vec::new();
        for qf in &self.quest_files {
            if let Some(icon) = qf.root.get("icon") {
                let id = crate::quests::model::item_display_id(icon);
                if !id.is_empty() { icons.push(id); }
            }
            if let Some(quests) = qf.root.get("quests").and_then(|v| v.as_list()) {
                for q in quests {
                    let icon = crate::quests::model::quest_display_icon(q);
                    if !icon.is_empty() { icons.push(icon); }
                }
            }
        }
        icons.sort();
        icons.dedup();

        let mut pending: Vec<String> = Vec::new();
        for icon in icons {
            if self.icon_texture_cache.contains_key(&icon) || self.icon_jobs_queued.contains(&icon) { continue; }
            if let Some(p) = resolve_item_icon_path(&asset_roots, &icon) {
                self.icon_texture_cache.insert(icon, Some(p));
                continue;
            }
            if let Some(p) = resolve_item_icon_from_disk_cache(&icon) {
                self.icon_texture_cache.insert(icon, Some(p));
                continue;
            }
            // Queue for jar lookup even if mods_dir is missing; worker will also try fallbacks later if we add any.
            if mods_dir.is_some() {
                self.icon_jobs_queued.insert(icon.clone());
                pending.push(icon);
            } else {
                self.icon_texture_cache.insert(icon, None);
            }
        }

        self.icon_loading_total = pending.len();
        if pending.is_empty() {
            self.icon_rx = None;
            return;
        }

        let md = mods_dir.unwrap();
        let jar_mods = std::sync::Arc::new(jar_mods);
        let pending = std::sync::Arc::new(std::sync::Mutex::new(std::collections::VecDeque::from(pending)));
        let worker_count = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 8);

        for _ in 0..worker_count {
            let tx = tx.clone();
            let md = md.clone();
            let jar_mods = jar_mods.clone();
            let pending = pending.clone();
            std::thread::spawn(move || loop {
                let next = {
                    let mut q = pending.lock().unwrap();
                    q.pop_front()
                };
                let Some(icon) = next else { break; };
                let resolved = resolve_item_icon_from_jars(&md, &jar_mods, &icon);
                if tx.send((icon, resolved)).is_err() {
                    break;
                }
            });
        }
    }
}


fn find_material_set_texture<R: std::io::Read + std::io::Seek>(archive: &mut zip::ZipArchive<R>, ns: &str, name: &str) -> Option<String> {
    // Handle common generated-material names like "<material>_ingot", "<material>_plate", etc.
    let suffixes = [
        "ingot_hot", "ingot_double", "ingot",
        "plate_double", "plate_dense", "plate",
        "dust_small", "dust_tiny", "dust",
        "nugget", "gem", "gear", "rod", "foil", "ring", "screw", "bolt", "spring", "wire", "rotor", "lens",
    ];
    let mut picked: Option<&str> = None;
    for s in suffixes {
        if name == s || name.ends_with(&format!("_{}", s)) {
            picked = Some(s);
            break;
        }
    }
    let suffix = picked?;

    // Prefer a few common material set directories; then fall back to any match.
    let preferred = [
        format!("assets/{}/textures/item/material_sets/metallic/{}.png", ns, suffix),
        format!("assets/{}/textures/item/material_sets/dull/{}.png", ns, suffix),
        format!("assets/{}/textures/item/material_sets/shiny/{}.png", ns, suffix),
        format!("assets/{}/textures/item/material_sets/bright/{}.png", ns, suffix),
    ];
    for rel in &preferred {
        if archive.by_name(rel).is_ok() { return Some(rel.clone()); }
    }

    // Fallback: scan names (cheap enough when only used as last resort).
    let needle = format!("/material_sets/");
    let tail = format!("/{}.png", suffix);
    for i in 0..archive.len() {
        let Ok(file) = archive.by_index(i) else { continue; };
        let name_in_zip = file.name().to_string();
        if name_in_zip.starts_with(&format!("assets/{}/textures/item/", ns))
            && name_in_zip.contains(&needle)
            && name_in_zip.ends_with(&tail)
        {
            return Some(name_in_zip);
        }
    }
    None
}

fn default_reward_table_item() -> snbt::SnbtValue {
    snbt::SnbtValue::Compound(vec![
        ("type".into(), snbt::SnbtValue::String("item".into())),
        ("item".into(), snbt::SnbtValue::String("minecraft:stone".into())),
        ("count".into(), snbt::SnbtValue::Long(1)),
        ("weight".into(), snbt::SnbtValue::Double(1.0)),
    ])
}

fn resolve_item_icon_from_jars(_mods_dir: &PathBuf, jar_mods: &[(PathBuf, Option<String>)], item: &str) -> Option<PathBuf> {
    let s = item.trim();
    let base = s.split('{').next().unwrap_or(s).split('[').next().unwrap_or(s);
    let (ns, name) = if let Some((ns, rest)) = base.split_once(':') { (ns, rest) } else { ("minecraft", base) };
    let name = name.trim();
    if ns.is_empty() || name.is_empty() { return None; }

    let mut rels: Vec<String> = Vec::new();
    if name.contains('/') || name.ends_with(".png") {
        // texture path icon (e.g. ae2:block/controller_lights or atm:textures/foo.png)
        let p = name.trim_start_matches('/');
        if p.ends_with(".png") {
            rels.push(format!("assets/{}/{}", ns, p));
        } else {
            rels.push(format!("assets/{}/{}.png", ns, p));
            rels.push(format!("assets/{}/textures/{}.png", ns, p));
            rels.push(format!("assets/{}/textures/item/{}.png", ns, p));
            rels.push(format!("assets/{}/textures/block/{}.png", ns, p));
            rels.push(format!("assets/{}/textures/gui/{}.png", ns, p));
        }
    } else {
        rels.push(format!("assets/{}/textures/item/{}.png", ns, name));
        rels.push(format!("assets/{}/textures/block/{}.png", ns, name));
        rels.push(format!("assets/{}/textures/items/{}.png", ns, name));
        rels.push(format!("assets/{}/textures/blocks/{}.png", ns, name));
    }

    let cache_base = match dirs_icon_cache_dir() { Some(p) => p, None => return None };
    let safe_name = name.replace(['/', '\\', ':'], "_");
    let out = cache_base.join(ns).join(format!("{}.png", safe_name));
    if out.exists() { return Some(out); }

    // Prefer jars whose mod_id matches namespace, then try all jars.
    let mut candidates: Vec<PathBuf> = Vec::new();
    let mut rest: Vec<PathBuf> = Vec::new();
    for (jar_path, mod_id) in jar_mods {
        let matches = mod_id.as_deref().map(|m| m.eq_ignore_ascii_case(ns)).unwrap_or(false)
            || jar_path.file_name().and_then(|x| x.to_str()).map(|n| n.to_lowercase().contains(&ns.to_lowercase())).unwrap_or(false);
        if matches { candidates.push(jar_path.clone()); } else { rest.push(jar_path.clone()); }
    }
    // if nothing matched by mod_id/filename, fall back to all
    if candidates.is_empty() { candidates = rest.clone(); rest.clear(); }
    candidates.extend(rest);

    for p in candidates {
        let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("").to_lowercase();
        if ext != "jar" && ext != "zip" { continue; }
        let file = match std::fs::File::open(&p) { Ok(f) => f, Err(_) => continue };
        let mut archive = match zip::ZipArchive::new(file) { Ok(a) => a, Err(_) => continue };
        if let Some(found) = find_icon_in_archive(&mut archive, ns, name, &rels) {
            if let Ok(mut zf) = archive.by_name(&found) {
                let mut buf = Vec::new();
                use std::io::Read;
                if zf.read_to_end(&mut buf).is_ok() {
                    if let Some(parent) = out.parent() { let _ = std::fs::create_dir_all(parent); }
                    if std::fs::write(&out, &buf).is_ok() {
                        return Some(out);
                    }
                }
            }
        }
    }
    None
}

fn find_icon_in_archive<R: std::io::Read + std::io::Seek>(archive: &mut zip::ZipArchive<R>, ns: &str, name: &str, rels: &[String]) -> Option<String> {
    // 1) direct texture paths
    for rel in rels {
        if archive.by_name(rel).is_ok() { return Some(rel.clone()); }
    }

    // 2) model-referenced texture (item model -> textures.layer0, block model -> textures.*)
    for model_rel in [
        format!("assets/{}/models/item/{}.json", ns, name),
        format!("assets/{}/models/block/{}.json", ns, name),
    ] {
        if let Some(tex) = texture_from_model(archive, &model_rel, 0) {
            let rel = texture_ref_to_path(ns, &tex);
            if archive.by_name(&rel).is_ok() { return Some(rel); }
            let tex_path = tex.split(':').nth(1).unwrap_or(&tex).trim_start_matches('/');
            let rel2 = format!("assets/{}/textures/{}.png", ns, tex_path);
            if archive.by_name(&rel2).is_ok() { return Some(rel2); }
        }
    }

    // 3) material-set fallback (e.g. alltheores:osmium_ingot -> textures/item/material_sets/metallic/ingot.png)
    if let Some(rel) = find_material_set_texture(archive, ns, name) {
        return Some(rel);
    }

    // 4) fuzzy: any texture file whose basename matches the item name
    let needle_item = format!("/{}.png", name.to_lowercase());
    let mut fallback: Option<String> = None;
    for i in 0..archive.len() {
        let Ok(file) = archive.by_index(i) else { continue; };
        let n = file.name().to_string();
        let nl = n.to_lowercase();
        if !nl.starts_with(&format!("assets/{}/textures/", ns.to_lowercase())) { continue; }
        if !nl.ends_with(".png") { continue; }
        if nl.ends_with(&needle_item) {
            if nl.contains("/textures/item/") { return Some(n); }
            if nl.contains("/textures/block/") && fallback.is_none() { fallback = Some(n.clone()); }
            if fallback.is_none() { fallback = Some(n); }
        }
    }
    fallback
}

fn texture_from_model<R: std::io::Read + std::io::Seek>(archive: &mut zip::ZipArchive<R>, model_rel: &str, depth: usize) -> Option<String> {
    if depth > 4 { return None; }
    let mut buf = String::new();
    {
        let mut f = archive.by_name(model_rel).ok()?;
        use std::io::Read;
        f.read_to_string(&mut buf).ok()?;
    }
    let v: serde_json::Value = serde_json::from_str(&buf).ok()?;
    if let Some(textures) = v.get("textures").and_then(|t| t.as_object()) {
        for key in ["layer0", "front", "top", "side", "particle", "all", "texture", "end", "inside", "0", "1"] {
            if let Some(s) = textures.get(key).and_then(|x| x.as_str()) {
                if !s.starts_with('#') { return Some(s.to_string()); }
            }
        }
        for (_k, val) in textures {
            if let Some(s) = val.as_str() {
                if !s.starts_with('#') { return Some(s.to_string()); }
            }
        }
    }
    if let Some(parent) = v.get("parent").and_then(|p| p.as_str()) {
        let parent_rel = model_ref_to_path(parent);
        if let Some(rel) = parent_rel {
            if let Some(found) = texture_from_model(archive, &rel, depth + 1) {
                return Some(found);
            }
        }
    }
    None
}

fn model_ref_to_path(model_ref: &str) -> Option<String> {
    let r = model_ref.trim();
    if r.is_empty() || r.starts_with('#') { return None; }
    let (ns, path) = if let Some((ns, p)) = r.split_once(':') { (ns, p) } else { ("minecraft", r) };
    let path = path.trim_start_matches('/');
    let path = if path.starts_with("models/") { path.to_string() } else { format!("models/{}", path) };
    let path = if path.ends_with(".json") { path } else { format!("{}.json", path) };
    Some(format!("assets/{}/{}", ns, path))
}

fn texture_ref_to_path(default_ns: &str, tex_ref: &str) -> String {
    let r = tex_ref.trim();
    let (ns, path) = if let Some((ns, p)) = r.split_once(':') { (ns, p) } else { (default_ns, r) };
    let path = path.trim_start_matches('/');
    let path = if path.starts_with("textures/") { path.to_string() } else { format!("textures/{}", path) };
    let path = if path.ends_with(".png") { path } else { format!("{}.png", path) };
    format!("assets/{}/{}", ns, path)
}

fn dirs_icon_cache_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))?;
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));
    let new = base.join("packbench").join("icon_cache");
    let old = base.join("kubequest").join("icon_cache");
    if new.exists() { Some(new) } else if old.exists() { Some(old) } else { Some(new) }
}

fn resolve_asset_path(asset_roots: &[PathBuf], asset: &str) -> Option<PathBuf> {
    // FTB quest images use namespaced paths like "atm:textures/questpics/aether/aether_cloud1.png"
    // Icons may use paths like "ae2:block/controller_lights" (no .png).
    let (namespace, rel) = if let Some((ns, rest)) = asset.split_once(':') {
        (ns, rest)
    } else {
        ("minecraft", asset)
    };
    let rel = rel.trim_start_matches('/');
    let rel_png = if rel.ends_with(".png") { None } else { Some(format!("{}.png", rel)) };
    for root in asset_roots {
        // root may be .../kubejs/assets (contains namespace dirs) OR .../resourcepacks/MyPack/assets
        let direct = root.join(namespace).join(rel);
        if direct.exists() { return Some(direct); }
        if let Some(rp) = &rel_png {
            let p = root.join(namespace).join(rp);
            if p.exists() { return Some(p); }
        }
        let nested = root.join("assets").join(namespace).join(rel);
        if nested.exists() { return Some(nested); }
        if let Some(rp) = &rel_png {
            let p = root.join("assets").join(namespace).join(rp);
            if p.exists() { return Some(p); }
        }
        let as_is = root.join(asset);
        if as_is.exists() { return Some(as_is); }
    }
    None
}

fn make_hex_id() -> String {
    // FTBQuests uses hex-like ids; keep it simple/random-ish from time.
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{:016X}", (nanos as u64) ^ ((nanos >> 17) as u64))
}

fn set_or_remove_str(v: &mut snbt::SnbtValue, key: &str, val: &str) {
    if val.trim().is_empty() { v.remove(key); } else { v.set(key, snbt::SnbtValue::String(val.to_string())); }
}

fn find_first_existing(base: &Path, candidates: &[&str]) -> Option<PathBuf> {
    for c in candidates {
        let p = base.join(c);
        if p.exists() { return Some(p); }
    }
    None
}

fn read_text_file(path: &Path) -> String {
    std::fs::read(path).map(|b| String::from_utf8_lossy(&b).to_string()).unwrap_or_default()
}

fn upsert_toml_string(text: &str, key: &str, value: &str) -> String {
    let mut out = String::new();
    let mut found = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        let is_key = trimmed.starts_with(&format!("{} =", key)) || trimmed.starts_with(&format!("{}=", key));
        if is_key {
            out.push_str(&format!("{} = \"{}\"\n", key, value.replace('\\', "\\\\").replace('"', "\\\"")));
            found = true;
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if !found {
        if !out.ends_with('\n') && !out.is_empty() { out.push('\n'); }
        out.push_str(&format!("{} = \"{}\"\n", key, value.replace('\\', "\\\\").replace('"', "\\\"")));
    }
    out
}

fn extract_toml_string_value(text: &str, key: &str) -> String {
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix(&format!("{} =", key)).or_else(|| t.strip_prefix(&format!("{}=", key))) {
            let rest = rest.trim();
            if let Some(v) = rest.strip_prefix('"').and_then(|x| x.strip_suffix('"')) {
                return v.to_string();
            }
            return rest.trim_matches('"').to_string();
        }
    }
    String::new()
}

impl PackBenchApp {
    fn refresh_pack_tools(&mut self, mp: &Modpack) {
        let cfg = mp.config.clone().unwrap_or_else(|| mp.minecraft.join("config"));

        // SDRP (Simple Discord Rich Presence)
        let sdrp = find_first_existing(&cfg, &[
            "sdrp-common.json5",
            "sdrp-common.json",
            "sdrp.json5",
            "sdrp.json",
            "sdrp-client.toml",
            "sdrp-common.toml",
        ]).unwrap_or_else(|| cfg.join("sdrp-common.json"));
        self.sdrp_path = sdrp.display().to_string();
        self.sdrp_text = if sdrp.exists() { read_text_file(&sdrp) } else { default_sdrp_config().to_string() };
        self.sdrp_dirty = false;

        // BisectHosting menu (bhmenu)
        let bhmenu = find_first_existing(&cfg, &[
            "bhmenu-client.toml",
            "bhmenu-common.toml",
            "bhmenu-client.properties",
            "bhmenu/client.toml",
            "bhmenu/bhmenu-client.toml",
        ]).unwrap_or_else(|| cfg.join("bhmenu-client.toml"));
        self.bhmenu_path = bhmenu.display().to_string();
        self.bhmenu_raw_text = if bhmenu.exists() { read_text_file(&bhmenu) } else { default_bhmenu_config().to_string() };
        let mut partner = extract_toml_string_value(&self.bhmenu_raw_text, "partner_id");
        if partner.is_empty() { partner = extract_toml_string_value(&self.bhmenu_raw_text, "partnerId"); }
        let mut pack = extract_toml_string_value(&self.bhmenu_raw_text, "pack_id");
        if pack.is_empty() { pack = extract_toml_string_value(&self.bhmenu_raw_text, "packId"); }
        self.bhmenu_partner_id = partner;
        self.bhmenu_pack_id = pack;
        self.bhmenu_dirty = false;

        // FancyMenu files
        self.fancymenu_files.clear();
        self.selected_fancymenu_file = None;
        self.fancymenu_file_text.clear();
        self.fancymenu_file_dirty = false;
        let fm = cfg.join("fancymenu");
        if fm.exists() {
            let mut files: Vec<PathBuf> = Vec::new();
            for entry in walkdir::WalkDir::new(&fm).min_depth(1).max_depth(3).into_iter().filter_map(|e| e.ok()) {
                let p = entry.path();
                if !p.is_file() { continue; }
                let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
                if matches!(ext.as_str(), "txt" | "json" | "properties" | "toml" | "db" | "md") {
                    files.push(p.to_path_buf());
                }
            }
            files.sort();
            self.fancymenu_files = files;
            // prefer title_screen_layout.txt
            if let Some((i, _)) = self.fancymenu_files.iter().enumerate().find(|(_,p)| p.to_string_lossy().to_lowercase().contains("title_screen_layout")) {
                self.select_fancymenu_file(i);
            }
        }
        self.pack_tool_status = "Pack tools loaded for current modpack.".into();
    }

    fn select_fancymenu_file(&mut self, idx: usize) {
        if let Some(p) = self.fancymenu_files.get(idx) {
            self.selected_fancymenu_file = Some(idx);
            self.fancymenu_file_text = read_text_file(p);
            self.fancymenu_file_dirty = false;
        }
    }

    fn save_fancymenu_file(&mut self) {
        let Some(idx) = self.selected_fancymenu_file else { self.pack_tool_status = "No FancyMenu file selected.".into(); return; };
        let Some(p) = self.fancymenu_files.get(idx).cloned() else { return; };
        match std::fs::write(&p, &self.fancymenu_file_text) {
            Ok(_) => { self.fancymenu_file_dirty = false; self.pack_tool_status = format!("Saved {}", p.display()); }
            Err(e) => { self.pack_tool_status = format!("Save failed: {e}"); }
        }
    }

    fn save_sdrp(&mut self) {
        let p = PathBuf::from(self.sdrp_path.trim());
        if self.sdrp_path.trim().is_empty() { self.pack_tool_status = "SDRP path is empty.".into(); return; }
        if let Some(parent) = p.parent() { let _ = std::fs::create_dir_all(parent); }
        match std::fs::write(&p, &self.sdrp_text) {
            Ok(_) => { self.sdrp_dirty = false; self.pack_tool_status = format!("Saved SDRP config: {}", p.display()); }
            Err(e) => { self.pack_tool_status = format!("Failed to save SDRP config: {e}"); }
        }
    }

    fn save_bhmenu(&mut self) {
        let p = PathBuf::from(self.bhmenu_path.trim());
        if self.bhmenu_path.trim().is_empty() { self.pack_tool_status = "BHMenu path is empty.".into(); return; }
        let mut text = self.bhmenu_raw_text.clone();
        if text.trim().is_empty() { text = default_bhmenu_config().to_string(); }
        // support both snake_case and camelCase key styles seen across versions
        let has_partner_snake = text.contains("partner_id");
        let has_partner_camel = text.contains("partnerId");
        let has_pack_snake = text.contains("pack_id");
        let has_pack_camel = text.contains("packId");
        if has_partner_camel || (!has_partner_snake && !has_partner_camel) {
            text = upsert_toml_string(&text, "partnerId", &self.bhmenu_partner_id);
        }
        if has_partner_snake {
            text = upsert_toml_string(&text, "partner_id", &self.bhmenu_partner_id);
        }
        if has_pack_camel || (!has_pack_snake && !has_pack_camel) {
            text = upsert_toml_string(&text, "pack_id", &self.bhmenu_pack_id);
        }
        if has_pack_snake {
            text = upsert_toml_string(&text, "pack_id", &self.bhmenu_pack_id);
        }
        if has_pack_camel {
            text = upsert_toml_string(&text, "packId", &self.bhmenu_pack_id);
        }
        // ensure both common keys exist when creating fresh file
        if !text.contains("partner_id") && !text.contains("partnerId") {
            text = upsert_toml_string(&text, "partner_id", &self.bhmenu_partner_id);
        }
        if !text.contains("pack_id") && !text.contains("packId") {
            text = upsert_toml_string(&text, "pack_id", &self.bhmenu_pack_id);
        }
        self.bhmenu_raw_text = text.clone();
        if let Some(parent) = p.parent() { let _ = std::fs::create_dir_all(parent); }
        match std::fs::write(&p, &text) {
            Ok(_) => { self.bhmenu_dirty = false; self.pack_tool_status = format!("Saved BisectHosting menu config: {}", p.display()); }
            Err(e) => { self.pack_tool_status = format!("Failed to save BHMenu config: {e}"); }
        }
    }

    fn ui_pack_tools(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.heading("Pack Tools");
            ui.label("FancyMenu, Simple Discord Rich Presence, BisectHosting");
        });
        ui.small("Quick editors for FancyMenu, Simple Discord Rich Presence, and BisectHosting server integration.");
        if !self.pack_tool_status.is_empty() {
            ui.colored_label(egui::Color32::LIGHT_GREEN, &self.pack_tool_status);
        }
        ui.separator();

        if self.modpack.is_none() {
            ui.label("Load a modpack first (Dashboard tab).");
            return;
        }

        egui::ScrollArea::vertical().auto_shrink([false,false]).show(ui, |ui| {
            // BisectHosting
            if self.ui.pack_bisect {
            ui.group(|ui| {
                ui.label(egui::RichText::new("BisectHosting Server Integration (bhmenu)").strong());
                ui.small("Edits partner_id / pack_id in bhmenu-client.toml. Pack ID can be blank.");
                ui.horizontal(|ui| {
                    ui.label("Config path:");
                    ui.add(egui::TextEdit::singleline(&mut self.bhmenu_path).desired_width(520.0));
                    if ui.button("Reload").clicked() {
                        let p = PathBuf::from(self.bhmenu_path.trim());
                        if p.exists() {
                            self.bhmenu_raw_text = read_text_file(&p);
                            self.bhmenu_partner_id = extract_toml_string_value(&self.bhmenu_raw_text, "partner_id").or_else_empty();
                            self.bhmenu_pack_id = extract_toml_string_value(&self.bhmenu_raw_text, "pack_id").or_else_empty();
                            self.bhmenu_dirty = false;
                            self.pack_tool_status = format!("Reloaded {}", p.display());
                        } else {
                            self.pack_tool_status = format!("File not found (will be created on save): {}", p.display());
                        }
                    }
                    if ui.button("Save").clicked() { self.save_bhmenu(); }
                    if ui.button("Open file location").clicked() {
                        let p = PathBuf::from(self.bhmenu_path.trim());
                        open_file_location(&p);
                    }
                });
                egui::Grid::new("bhmenu_fields").num_columns(2).spacing([8.0,4.0]).show(ui, |ui| {
                    ui.label("Partner ID");
                    if ui.text_edit_singleline(&mut self.bhmenu_partner_id).changed() { self.bhmenu_dirty = true; }
                    ui.end_row();
                    ui.label("Pack ID (optional)");
                    if ui.text_edit_singleline(&mut self.bhmenu_pack_id).changed() { self.bhmenu_dirty = true; }
                    ui.end_row();
                });
                if self.bhmenu_dirty { ui.colored_label(egui::Color32::YELLOW, "Unsaved changes"); }
                ui.collapsing("Raw bhmenu config (advanced)", |ui| {
                    egui::ScrollArea::vertical().max_height(180.0).id_salt("bhmenu_raw").show(ui, |ui| {
                        let r = ui.add(egui::TextEdit::multiline(&mut self.bhmenu_raw_text).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY).desired_rows(10));
                        if r.changed() { self.bhmenu_dirty = true; }
                    });
                    ui.small("Save will also upsert partner_id/pack_id from the fields above.");
                });
            });

            ui.add_space(8.0);
            }

            // Simple Discord Rich Presence
            if self.ui.pack_sdrp {
            ui.group(|ui| {
                ui.label(egui::RichText::new("Simple Discord Rich Presence (SDRP)").strong());
                ui.small("Edits the SDRP config (usually config/sdrp-common.json or .json5). Use the Discord Application ID from the Discord Developer Portal.");
                ui.horizontal(|ui| {
                    ui.label("Config path:");
                    ui.add(egui::TextEdit::singleline(&mut self.sdrp_path).desired_width(520.0));
                    if ui.button("Reload").clicked() {
                        let p = PathBuf::from(self.sdrp_path.trim());
                        if p.exists() { self.sdrp_text = read_text_file(&p); self.sdrp_dirty = false; self.pack_tool_status = format!("Reloaded {}", p.display()); }
                        else { self.pack_tool_status = format!("File not found (will be created on save): {}", p.display()); }
                    }
                    if ui.button("Save").clicked() { self.save_sdrp(); }
                    if ui.button("Load default template").clicked() { self.sdrp_text = default_sdrp_config().to_string(); self.sdrp_dirty = true; }
                    if ui.button("Open file location").clicked() {
                        let p = PathBuf::from(self.sdrp_path.trim());
                        open_file_location(&p);
                    }
                });
                if self.sdrp_dirty { ui.colored_label(egui::Color32::YELLOW, "Unsaved changes"); }
                egui::ScrollArea::vertical().max_height(260.0).id_salt("sdrp_text").show(ui, |ui| {
                    let r = ui.add(egui::TextEdit::multiline(&mut self.sdrp_text).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY).desired_rows(14));
                    if r.changed() { self.sdrp_dirty = true; }
                });
                ui.small("Tip: set clientId/application ID and your menu/dimension messages/images per the mod's config schema.");
            });

            ui.add_space(8.0);
            }

            // FancyMenu
            if self.ui.pack_fancymenu {
            ui.group(|ui| {
                ui.label(egui::RichText::new("FancyMenu (custom main menu)").strong());
                ui.small("Quick access to config/fancymenu files (layouts, options, customizablemenus, custom GUIs, variables).");
                let fm_dir = self.modpack.as_ref().map(|m| m.minecraft.join("config/fancymenu")).unwrap_or_default();
                ui.horizontal(|ui| {
                    ui.label(format!("Folder: {}", fm_dir.display()));
                    if ui.button("Open folder").clicked() { let _ = open::that(&fm_dir); }
                    if ui.button("Open folder location").clicked() { open_file_location(&fm_dir); }
                    if ui.button("Refresh file list").clicked() {
                        if let Some(mp) = self.modpack.clone() { self.refresh_pack_tools(&mp); }
                    }
                });
                ui.separator();
                egui::SidePanel::left("fm_files").resizable(true).default_width(260.0).width_range(80.0..=900.0).show_inside(ui, |ui| {
                    ui.label("FancyMenu files");
                    egui::ScrollArea::vertical().max_height(260.0).id_salt("fm_files_scroll").show(ui, |ui| {
                        for i in 0..self.fancymenu_files.len() {
                            let p = self.fancymenu_files[i].clone();
                            let name = p.strip_prefix(&fm_dir).unwrap_or(&p).to_string_lossy().replace('\\', "/");
                            let selected = self.selected_fancymenu_file == Some(i);
                            if ui.selectable_label(selected, name).clicked() {
                                self.select_fancymenu_file(i);
                            }
                        }
                    });
                });
                egui::CentralPanel::default().show_inside(ui, |ui| {
                    let sel_name = self.selected_fancymenu_file.and_then(|i| self.fancymenu_files.get(i)).map(|p| p.display().to_string()).unwrap_or_else(|| "(no file selected)".to_string());
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(sel_name).small());
                        if self.fancymenu_file_dirty { ui.colored_label(egui::Color32::YELLOW, "modified"); }
                        if ui.button("Save file").clicked() { self.save_fancymenu_file(); }
                        if ui.button("Reload file").clicked() {
                            if let Some(i) = self.selected_fancymenu_file { self.select_fancymenu_file(i); self.pack_tool_status = "Reloaded FancyMenu file.".into(); }
                        }
                        if ui.button("Open file location").clicked() {
                            if let Some(i) = self.selected_fancymenu_file {
                                if let Some(p) = self.fancymenu_files.get(i) {
                                    open_file_location(p);
                                }
                            }
                        }
                    });
                    egui::ScrollArea::both().max_height(260.0).id_salt("fm_editor").show(ui, |ui| {
                        let r = ui.add(egui::TextEdit::multiline(&mut self.fancymenu_file_text).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY).desired_rows(14).code_editor());
                        if r.changed() { self.fancymenu_file_dirty = true; }
                    });
                });
            });
            }
        });
    }

    fn refresh_db_view(&mut self) {
        let Some(db) = self.mod_scan_db.as_ref() else {
            self.db_status = "Cache DB unavailable.".into();
            self.db_rows.clear();
            self.db_stats = crate::modpack::db::DbStats::default();
            return;
        };
        match db.stats() {
            Ok(s) => self.db_stats = s,
            Err(e) => { self.db_status = format!("DB stats error: {e:#}"); return; }
        }
        match db.list_recent_scans(500) {
            Ok(rows) => { self.db_rows = rows; self.db_status = format!("Loaded {} cached jar scan(s).", self.db_rows.len()); }
            Err(e) => { self.db_status = format!("DB list error: {e:#}"); }
        }
    }

    fn ui_database(&mut self, ui: &mut egui::Ui) {
        if self.db_rows.is_empty() && self.db_stats.jar_scans == 0 && self.db_status.is_empty() {
            self.refresh_db_view();
        }
        ui.horizontal_wrapped(|ui| {
            ui.heading("Mod Scan Database");
            if ui.button("Refresh").clicked() { self.refresh_db_view(); }
            if ui.button("Purge all cache").clicked() {
                if let Some(db) = self.mod_scan_db.as_ref() {
                    match db.clear_all() {
                        Ok(_) => { self.db_status = "Purged all cached jar scans.".into(); self.refresh_db_view(); }
                        Err(e) => self.db_status = format!("Purge failed: {e:#}"),
                    }
                } else {
                    self.db_status = "Cache DB unavailable.".into();
                }
            }
            if ui.button("Open DB location").clicked() {
                if let Some(db) = self.mod_scan_db.as_ref() { open_file_location(&db.path); }
            }
        });
        ui.separator();

        let db_path = self.mod_scan_db.as_ref().map(|d| d.path.display().to_string()).unwrap_or_else(|| "(unavailable)".to_string());
        let icon_cache = crate::modpack::db::global_icon_cache_dir().map(|p| p.display().to_string()).unwrap_or_else(|| "(unavailable)".to_string());
        ui.label(format!("DB: {}", db_path));
        ui.label(format!("Icon cache: {}", icon_cache));
        ui.small(format!("Rows — jar_scans: {}, jar_items: {}, jar_item_names: {}, jar_assets: {} | DB size: {} bytes",
            self.db_stats.jar_scans, self.db_stats.item_rows, self.db_stats.name_rows, self.db_stats.asset_rows, self.db_stats.db_size_bytes));
        ui.add_space(6.0);
        ui.group(|ui| {
            ui.label(egui::RichText::new("Database location (SQLite file path)").strong());
            ui.small("Set a custom SQLite database file path (local file or a synced/mounted path). Leave empty to use the default PackBench data location. External SQL servers are not supported yet.");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.app_state.mod_db_path).desired_width(520.0).hint_text("Empty = default local SQLite DB"));
                if ui.button("Apply / Reopen").clicked() {
                    let p = self.app_state.mod_db_path.trim().to_string();
                    let res = if p.is_empty() { ModCacheDb::open_default() } else { ModCacheDb::open_path(std::path::PathBuf::from(&p)) };
                    match res {
                        Ok(db) => {
                            self.mod_scan_db = Some(db);
                            let _ = self.app_state.save();
                            self.db_rows.clear();
                            self.db_stats = crate::modpack::db::DbStats::default();
                            self.refresh_db_view();
                            self.db_status = "Database opened.".into();
                        }
                        Err(e) => { self.db_status = format!("Failed to open DB: {e:#}"); }
                    }
                }
                if ui.button("Use default").clicked() {
                    self.app_state.mod_db_path.clear();
                    match ModCacheDb::open_default() {
                        Ok(db) => { self.mod_scan_db = Some(db); let _ = self.app_state.save(); self.db_rows.clear(); self.db_stats = crate::modpack::db::DbStats::default(); self.refresh_db_view(); self.db_status = "Using default database.".into(); }
                        Err(e) => self.db_status = format!("Failed to open default DB: {e:#}"),
                    }
                }
            });
        });
        if !self.db_status.is_empty() { ui.colored_label(egui::Color32::LIGHT_BLUE, &self.db_status); }
        ui.separator();

        ui.horizontal(|ui| {
            ui.label("Filter:");
            ui.text_edit_singleline(&mut self.db_filter);
            if ui.button("Clear").clicked() { self.db_filter.clear(); }
        });
        ui.separator();

        let filter = self.db_filter.to_lowercase();
        let mut delete_fp: Option<String> = None;
        egui::ScrollArea::vertical().auto_shrink([false,false]).show(ui, |ui| {
            egui::Grid::new("db_rows_grid").striped(true).min_col_width(60.0).show(ui, |ui| {
                ui.strong("Mod"); ui.strong("Version"); ui.strong("Items"); ui.strong("Assets"); ui.strong("Scanned at (unix)"); ui.strong("Jar"); ui.strong("Action"); ui.end_row();
                for row in &self.db_rows {
                    let hay = format!("{} {} {} {}", row.mod_id, row.name, row.version, row.jar_path).to_lowercase();
                    if !filter.is_empty() && !hay.contains(&filter) { continue; }
                    ui.label(if row.name.is_empty() { &row.mod_id } else { &row.name });
                    ui.label(&row.version);
                    ui.label(row.item_count.to_string());
                    ui.label(row.asset_count.to_string());
                    ui.label(row.scanned_at.to_string());
                    ui.label(std::path::Path::new(&row.jar_path).file_name().and_then(|s| s.to_str()).unwrap_or(&row.jar_path));
                    if ui.small_button("Delete row").clicked() { delete_fp = Some(row.fingerprint.clone()); }
                    ui.end_row();
                }
            });
        });

        if let Some(fp) = delete_fp {
            if let Some(db) = self.mod_scan_db.as_ref() {
                match db.delete_scan(&fp) {
                    Ok(_) => { self.db_status = "Deleted cached scan row.".into(); self.refresh_db_view(); }
                    Err(e) => self.db_status = format!("Delete failed: {e:#}"),
                }
            }
        }
    }
}

trait OrElseEmpty {
    fn or_else_empty(self) -> String;
}
impl OrElseEmpty for String {
    fn or_else_empty(self) -> String { self }
}

fn default_bhmenu_config() -> &'static str {
    r#"# BisectHosting Server Integration Mod config
# partner_id = your BisectHosting partner id
# pack_id = modpack id (can be blank)
partner_id = ""
pack_id = ""
"#
}

fn default_sdrp_config() -> &'static str {
    r#"{
  "clientId": 0,
  "enabled": true,
  "screenEvent": true,
  "clientJoinEvent": true,
  "logState": false,
  "buttons": []
}
"#
}

impl PackBenchApp {
    fn ui_panel_size(&self, key: &str, default: f32) -> f32 {
        self.app_state.ui_panel_sizes.get(key).copied().unwrap_or(default).clamp(120.0, 1200.0)
    }

    fn remember_ui_panel_size(&mut self, key: &str, width: f32) {
        if !width.is_finite() || width <= 0.0 { return; }
        let prev = self.app_state.ui_panel_sizes.get(key).copied();
        if prev.map(|p| (p - width).abs() < 1.0).unwrap_or(false) { return; }
        self.app_state.ui_panel_sizes.insert(key.to_string(), width);
        let _ = self.app_state.save();
    }
}


