use anyhow::{Context, Result};
use eframe::egui;
use std::path::{Path, PathBuf};

use crate::kubejs::model::{KubeJsProject, ScriptKind};
use crate::kubejs::scan::scan_kubejs;
use crate::modpack::jar::{scan_mods_dir, JarModInfo};
use crate::modpack::modlist::{parse_modlist_html, ModEntry};
use crate::modpack::index::ModIndex;
use crate::modpack::Modpack;
use crate::quests::loader::{load_quests_dir, save_quest_file};
use crate::quests::model::{summarize_quests, QuestFile, QuestFileKind, QuestSummary};
use crate::util::snbt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Dashboard,
    KubeJs,
    Quests,
    Mods,
    Items,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ThemeMode {
    Dark,
    Light,
}

pub struct KubeQuestApp {
    tab: Tab,
    theme: ThemeMode,
    modpack_path_input: String,
    modpack: Option<Modpack>,
    status: String,

    // KubeJS
    kube_project: Option<KubeJsProject>,
    selected_script: Option<usize>,
    script_text: String,
    script_dirty: bool,
    script_filter: String,
    script_kind_filter: Option<ScriptKind>,
    new_script_name: String,
    new_script_kind: ScriptKind,

    // Quests
    quest_files: Vec<QuestFile>,
    selected_quest_file: Option<usize>,
    selected_quest: Option<usize>,
    quest_filter: String,
    quest_editor_raw: String,
    quest_editor_dirty: bool,
    quest_message: String,

    // Mods
    mod_entries: Vec<ModEntry>,
    jar_mods: Vec<JarModInfo>,
    mod_filter: String,
    show_jars: bool,

    // Item/mod index
    mod_index: ModIndex,
    selected_mod_id: Option<String>,
    item_filter: String,
    group_by_namespace: bool,
}

impl KubeQuestApp {
    pub fn new(_cc: &eframe::CreationContext<'_>, modpack_path: Option<PathBuf>) -> Self {
        let mut app = Self {
            tab: Tab::Dashboard,
            theme: ThemeMode::Dark,
            modpack_path_input: modpack_path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            modpack: None,
            status: "Point at a modpack instance folder to begin.".to_string(),
            kube_project: None,
            selected_script: None,
            script_text: String::new(),
            script_dirty: false,
            script_filter: String::new(),
            script_kind_filter: None,
            new_script_name: String::new(),
            new_script_kind: ScriptKind::Server,
            quest_files: Vec::new(),
            selected_quest_file: None,
            selected_quest: None,
            quest_filter: String::new(),
            quest_editor_raw: String::new(),
            quest_editor_dirty: false,
            quest_message: String::new(),
            mod_entries: Vec::new(),
            jar_mods: Vec::new(),
            mod_filter: String::new(),
            show_jars: false,
            mod_index: ModIndex::default(),
            selected_mod_id: None,
            item_filter: String::new(),
            group_by_namespace: true,
        };

        if let Some(p) = modpack_path {
            let _ = app.load_modpack(&p);
        }
        app
    }

    fn load_modpack(&mut self, path: &Path) -> Result<()> {
        let mp = Modpack::discover(path).context("discover modpack")?;
        self.status = format!("Loaded modpack: {}", mp.name());

        // kubejs
        self.kube_project = mp.kubejs.as_ref().map(|p| scan_kubejs(p).unwrap_or_else(|_| KubeJsProject { root: p.clone(), scripts: vec![] }));
        self.selected_script = None;
        self.script_text.clear();
        self.script_dirty = false;

        // quests
        self.quest_files = mp.ftbquests.as_ref()
            .map(|p| load_quests_dir(p).unwrap_or_default())
            .unwrap_or_default();
        self.selected_quest_file = None;
        self.selected_quest = None;
        self.quest_editor_raw.clear();
        self.quest_editor_dirty = false;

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

        self.modpack = Some(mp);
        Ok(())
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

    fn save_current_script(&mut self) {
        let Some(path) = self.selected_script_path() else { self.status = "No script selected.".into(); return; };
        match std::fs::write(&path, &self.script_text) {
            Ok(_) => { self.script_dirty = false; self.status = format!("Saved {}", path.display()); }
            Err(e) => { self.status = format!("Save failed: {e}"); }
        }
    }

    fn create_new_script(&mut self) {
        let Some(mp) = self.modpack.as_ref() else { self.status = "Load a modpack first.".into(); return; };
        let Some(kube_root) = mp.kubejs.clone() else { self.status = "No kubejs folder found in modpack.".into(); return; };
        let name = self.new_script_name.trim();
        if name.is_empty() { self.status = "Enter a script name.".into(); return; }
        let (dir, template) = match self.new_script_kind {
            ScriptKind::Server => ("server_scripts", SERVER_TEMPLATE),
            ScriptKind::Startup => ("startup_scripts", STARTUP_TEMPLATE),
            ScriptKind::Client => ("client_scripts", CLIENT_TEMPLATE),
            _ => ("server_scripts", SERVER_TEMPLATE),
        };
        let mut file_name = name.to_string();
        if !file_name.ends_with(".js") { file_name.push_str(".js"); }
        let path = kube_root.join(dir).join(&file_name);
        if let Some(parent) = path.parent() { let _ = std::fs::create_dir_all(parent); }
        if path.exists() { self.status = format!("File already exists: {}", path.display()); return; }
        let content = template.replace("__NAME__", name);
        match std::fs::write(&path, &content) {
            Ok(_) => {
                self.status = format!("Created {}", path.display());
                self.new_script_name.clear();
                // rescan
                self.kube_project = scan_kubejs(&kube_root).ok();
                // select new file
                if let Some(proj) = &self.kube_project {
                    if let Some((i, _)) = proj.scripts.iter().enumerate().find(|(_, s)| s.path == path) {
                        self.selected_script = Some(i);
                        self.script_text = content;
                        self.script_dirty = false;
                    }
                }
            }
            Err(e) => self.status = format!("Failed to create script: {e}"),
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
        if qf.kind == QuestFileKind::Chapter {
            if let Some(qidx) = self.selected_quest {
                if let Some(q) = qf.root.get("quests").and_then(|v| v.as_list()).and_then(|l| l.get(qidx)) {
                    self.quest_editor_raw = snbt::to_pretty_snbt(q);
                    self.quest_editor_dirty = false;
                    return;
                }
            }
        }
        // fallback: whole file
        self.quest_editor_raw = snbt::to_pretty_snbt(&qf.root);
        self.quest_editor_dirty = false;
    }

    fn apply_quest_editor(&mut self) {
        let Some(qf_idx) = self.selected_quest_file else { return; };
        let Some(qf) = self.quest_files.get_mut(qf_idx) else { return; };
        match snbt::parse(&self.quest_editor_raw) {
            Ok(val) => {
                if qf.kind == QuestFileKind::Chapter {
                    if let Some(qidx) = self.selected_quest {
                        if let Some(quests) = qf.root.get("quests").cloned() {
                            if let snbt::SnbtValue::List(mut list) = quests {
                                if qidx < list.len() {
                                    list[qidx] = val;
                                    qf.root.set("quests", snbt::SnbtValue::List(list));
                                    self.quest_editor_dirty = true;
                                    self.quest_message = "Applied edit to quest (not saved to disk yet).".into();
                                    return;
                                }
                            }
                        }
                        self.quest_message = "Could not locate quest in chapter.".into();
                    } else {
                        // whole file
                        qf.root = val;
                        self.quest_editor_dirty = true;
                        self.quest_message = "Applied edit to file (not saved to disk yet).".into();
                    }
                } else {
                    qf.root = val;
                    self.quest_editor_dirty = true;
                    self.quest_message = "Applied edit to file (not saved to disk yet).".into();
                }
            }
            Err(e) => {
                self.quest_message = format!("SNBT parse error: {e:#}");
            }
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
        // Simple grid layout preserving order
        let cols = 8usize;
        let spacing = 2.0f64;
        for (i, q) in quests.iter_mut().enumerate() {
            let row = (i / cols) as f64;
            let col = (i % cols) as f64;
            q.set("x", snbt::SnbtValue::Double(col * spacing));
            q.set("y", snbt::SnbtValue::Double(row * spacing));
        }
        qf.root.set("quests", snbt::SnbtValue::List(quests));
        self.quest_editor_dirty = true;
        self.reload_selected_quest_editor();
        self.quest_message = "Auto-laid out quests in a grid (not saved yet).".into();
    }
}

impl eframe::App for KubeQuestApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.apply_theme(ctx);
        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.heading(egui::RichText::new("KubeQuest").strong());
                ui.label(egui::RichText::new("KubeJS + FTBQuests Workbench").weak());
                ui.separator();
                ui.selectable_value(&mut self.tab, Tab::Dashboard, "Dashboard");
                ui.selectable_value(&mut self.tab, Tab::KubeJs, "KubeJS");
                ui.selectable_value(&mut self.tab, Tab::Quests, "FTBQuests");
                ui.selectable_value(&mut self.tab, Tab::Mods, "Mods");
                ui.selectable_value(&mut self.tab, Tab::Items, "Items / Groups");
                ui.separator();
                ui.label("Modpack:");
                ui.add(egui::TextEdit::singleline(&mut self.modpack_path_input).desired_width(360.0).hint_text("Path to Prism instance or minecraft folder"));
                if ui.button("Load").clicked() {
                    let p = PathBuf::from(self.modpack_path_input.trim().trim_matches('"'));
                    match self.load_modpack(&p) {
                        Ok(_) => {}
                        Err(e) => self.status = format!("Failed to load: {e:#}"),
                    }
                }
                if ui.button("Browse...").clicked() {
                    self.pick_modpack_folder();
                }
                ui.separator();
                let theme_label = match self.theme { ThemeMode::Dark => "Theme: Dark", ThemeMode::Light => "Theme: Light" };
                if ui.button(theme_label).clicked() {
                    self.theme = match self.theme { ThemeMode::Dark => ThemeMode::Light, ThemeMode::Light => ThemeMode::Dark };
                }
            });
        });

        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(&self.status);
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            match self.tab {
                Tab::Dashboard => self.ui_dashboard(ui),
                Tab::KubeJs => self.ui_kubejs(ui),
                Tab::Quests => self.ui_quests(ui),
                Tab::Mods => self.ui_mods(ui),
                Tab::Items => self.ui_items(ui),
            }
        });
    }
}

impl KubeQuestApp {
    fn apply_theme(&self, ctx: &egui::Context) {
        let mut visuals = match self.theme {
            ThemeMode::Dark => egui::Visuals::dark(),
            ThemeMode::Light => egui::Visuals::light(),
        };
        // KubeQuest accent (emerald/teal) + readable contrast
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

    fn ui_dashboard(&mut self, ui: &mut egui::Ui) {
        ui.heading("Modpack Workspace");
        ui.add_space(8.0);
        if let Some(mp) = &self.modpack {
            ui.group(|ui| {
                ui.label(mp.summary());
            });
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.group(|ui| {
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new("KubeJS").strong());
                        let count = self.kube_project.as_ref().map(|p| p.scripts.len()).unwrap_or(0);
                        ui.label(format!("{} script/asset files scanned", count));
                        if ui.button("Open KubeJS workspace").clicked() { self.tab = Tab::KubeJs; }
                    });
                });
                ui.group(|ui| {
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new("FTBQuests").strong());
                        let chapters = self.quest_files.iter().filter(|f| f.kind == QuestFileKind::Chapter).count();
                        let quests: usize = self.quest_files.iter().map(|f| f.quest_count()).sum();
                        ui.label(format!("{} chapters, {} quests total", chapters, quests));
                        if ui.button("Open Quests workspace").clicked() { self.tab = Tab::Quests; }
                    });
                });
                ui.group(|ui| {
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new("Mods").strong());
                        ui.label(format!("{} mod records, {} jars scanned", self.mod_index.mods.len(), self.jar_mods.len()));
                        if ui.button("Open Mods").clicked() { self.tab = Tab::Mods; }
                    });
                });
                ui.group(|ui| {
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new("Items / Groups").strong());
                        let items: usize = self.mod_index.items_by_mod.values().map(|s| s.len()).sum();
                        let nss = self.mod_index.items_by_mod.len();
                        ui.label(format!("{} item IDs across {} namespaces", items, nss));
                        if ui.button("Open Items / Groups").clicked() { self.tab = Tab::Items; }
                    });
                });
            });

            ui.add_space(10.0);
            ui.collapsing("ProbeJS / data integration notes", |ui| {
                ui.label("ProbeJS definitions are used for recipe/item/type autocomplete in-game. This tool detects probe dumps if present.");
                if mp.probe_dirs.is_empty() {
                    ui.label("Status: no ProbeJS dump found in this instance.");
                    ui.label("Tip: run ProbeJS in-game (e.g. /probejs dump) then reload this modpack. Common locations: kubejs/probe, kubejs/config/probejs.json, .probe.");
                } else {
                    ui.label("Detected ProbeJS-related paths:");
                    for p in &mp.probe_dirs { ui.monospace(p.display().to_string()); }
                }
            });
        } else {
            ui.label("No modpack loaded.");
            ui.label("Use the path box above. Example:");
            ui.monospace(r"C:\Users\Owner\AppData\Roaming\PrismLauncher\instances\Testing Modpack For Quest-KUBE Tool");
        }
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

        egui::SidePanel::left("kubejs_list").resizable(true).default_width(320.0).show_inside(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Filter:");
                ui.text_edit_singleline(&mut self.script_filter);
            });
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.script_kind_filter, None, "All");
                ui.selectable_value(&mut self.script_kind_filter, Some(ScriptKind::Startup), "startup");
                ui.selectable_value(&mut self.script_kind_filter, Some(ScriptKind::Server), "server");
                ui.selectable_value(&mut self.script_kind_filter, Some(ScriptKind::Client), "client");
                ui.selectable_value(&mut self.script_kind_filter, Some(ScriptKind::Asset), "assets");
            });
            ui.separator();
            ui.label("New script:");
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("new_kind")
                    .selected_text(self.new_script_kind.label())
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.new_script_kind, ScriptKind::Server, "server");
                        ui.selectable_value(&mut self.new_script_kind, ScriptKind::Startup, "startup");
                        ui.selectable_value(&mut self.new_script_kind, ScriptKind::Client, "client");
                    });
                ui.text_edit_singleline(&mut self.new_script_name);
                if ui.button("Create").clicked() {
                    do_create_script = true;
                }
            });
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink([false,false]).show(ui, |ui| {
                let filter = self.script_filter.to_lowercase();
                let kind_filter = self.script_kind_filter.clone();
                for (i, s) in proj.scripts.iter().enumerate() {
                    if let Some(kind) = &kind_filter {
                        if &s.kind != kind { continue; }
                    }
                    if !filter.is_empty() && !s.rel.to_lowercase().contains(&filter) { continue; }
                    let label = format!("[{}] {}", s.kind.label(), s.rel);
                    let selected = self.selected_script == Some(i);
                    if ui.selectable_label(selected, label).clicked() {
                        open_script = Some(i);
                    }
                }
            });
        });

        if do_create_script {
            self.create_new_script();
        }
        if let Some(i) = open_script {
            if let Some(s) = self.kube_project.as_ref().and_then(|p| p.scripts.get(i)).cloned() {
                match std::fs::read_to_string(&s.path) {
                    Ok(text) => {
                        self.selected_script = Some(i);
                        self.script_text = text;
                        self.script_dirty = false;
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
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(selected_name).strong());
                if self.script_dirty { ui.colored_label(egui::Color32::YELLOW, "modified"); }
                if ui.button("Save").clicked() { self.save_current_script(); }
                if ui.button("Reload from disk").clicked() {
                    if let Some(i) = self.selected_script {
                        if let Some(s) = proj.scripts.get(i) {
                            if let Ok(text) = std::fs::read_to_string(&s.path) {
                                self.script_text = text;
                                self.script_dirty = false;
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
            });
            ui.separator();

            ui.horizontal(|ui| {
                ui.label("Snippets:");
                if ui.button("Recipe event").clicked() { self.insert_snippet(SNIPPET_RECIPE_EVENT); }
                if ui.button("Shaped recipe").clicked() { self.insert_snippet(SNIPPET_SHAPED); }
                if ui.button("Shapeless").clicked() { self.insert_snippet(SNIPPET_SHAPELESS); }
                if ui.button("Smelting").clicked() { self.insert_snippet(SNIPPET_SMELTING); }
                if ui.button("Remove recipes").clicked() { self.insert_snippet(SNIPPET_REMOVE); }
                if ui.button("Startup item").clicked() { self.insert_snippet(SNIPPET_STARTUP_ITEM); }
            });
            ui.separator();

            egui::ScrollArea::both().auto_shrink([false,false]).show(ui, |ui| {
                let response = ui.add(
                    egui::TextEdit::multiline(&mut self.script_text)
                        .font(egui::TextStyle::Monospace)
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .lock_focus(true)
                        .desired_rows(40)
                );
                if response.changed() { self.script_dirty = true; }
            });
        });
    }

    fn insert_snippet(&mut self, snippet: &str) {
        if !self.script_text.is_empty() && !self.script_text.ends_with('\n') {
            self.script_text.push('\n');
        }
        self.script_text.push_str(snippet);
        if !self.script_text.ends_with('\n') { self.script_text.push('\n'); }
        self.script_dirty = true;
    }

    fn ui_quests(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("FTBQuests Workspace");
            let chapters = self.quest_files.iter().filter(|f| f.kind == QuestFileKind::Chapter).count();
            ui.label(format!("{} files / {} chapters", self.quest_files.len(), chapters));
        });
        ui.separator();

        if self.quest_files.is_empty() {
            ui.label("No FTBQuests data found. Load a modpack with config/ftbquests/quests.");
            return;
        }

        // Clone lightweight metadata for listing to avoid borrow conflicts.
        let file_list: Vec<(usize, String, QuestFileKind, usize)> = self.quest_files.iter().enumerate()
            .map(|(i, f)| (i, f.display_title(), f.kind.clone(), f.quest_count()))
            .collect();

        egui::SidePanel::left("quests_files").resizable(true).default_width(280.0).show_inside(ui, |ui| {
            ui.label("Quest files");
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink([false,false]).show(ui, |ui| {
                for (i, title, kind, qcount) in &file_list {
                    let label = match kind {
                        QuestFileKind::Chapter => format!("📘 {} ({} quests)", title, qcount),
                        QuestFileKind::Data => format!("⚙ {}", title),
                        QuestFileKind::ChapterGroups => format!("🗂 {}", title),
                        QuestFileKind::RewardTable => format!("🎁 {}", title),
                        QuestFileKind::Lang => format!("🌐 {}", title),
                        QuestFileKind::Other => format!("📄 {}", title),
                    };
                    let selected = self.selected_quest_file == Some(*i);
                    if ui.selectable_label(selected, label).clicked() {
                        self.selected_quest_file = Some(*i);
                        self.selected_quest = None;
                        self.reload_selected_quest_editor();
                        self.quest_message.clear();
                    }
                }
            });
        });

        egui::SidePanel::right("quest_detail").resizable(true).default_width(420.0).show_inside(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Editor");
                if self.quest_editor_dirty { ui.colored_label(egui::Color32::YELLOW, "unsaved"); }
                if ui.button("Apply to memory").clicked() { self.apply_quest_editor(); }
                if ui.button("Save file to disk").clicked() { self.save_current_quest_file(); }
            });
            ui.horizontal(|ui| {
                if ui.button("Reload editor").clicked() { self.reload_selected_quest_editor(); }
                if ui.button("Add new quest").clicked() { self.add_new_quest(); }
                if ui.button("Auto-layout grid").clicked() { self.auto_layout_selected_chapter(); }
            });
            if !self.quest_message.is_empty() {
                ui.colored_label(egui::Color32::LIGHT_BLUE, &self.quest_message);
            }
            ui.separator();
            ui.label("SNBT (edit the selected quest or the whole file):");
            egui::ScrollArea::both().auto_shrink([false,false]).id_salt("quest_editor_scroll").show(ui, |ui| {
                let resp = ui.add(
                    egui::TextEdit::multiline(&mut self.quest_editor_raw)
                        .font(egui::TextStyle::Monospace)
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .desired_rows(35)
                        .lock_focus(true)
                );
                if resp.changed() { /* raw edits are applied via button to avoid partial parse spam */ }
            });
        });

        egui::CentralPanel::default().show_inside(ui, |ui| {
            let Some(qf_idx) = self.selected_quest_file else {
                ui.label("Select a quest file from the left.");
                return;
            };
            let Some(qf) = self.quest_files.get(qf_idx).cloned() else { return; };

            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(qf.display_title()).strong());
                ui.label(format!("({})", qf.path.display()));
            });
            ui.separator();

            match qf.kind {
                QuestFileKind::Chapter => {
                    ui.horizontal(|ui| {
                        ui.label("Filter quests:");
                        ui.text_edit_singleline(&mut self.quest_filter);
                    });
                    let summaries = summarize_quests(&qf.root);
                    let filter = self.quest_filter.to_lowercase();
                    egui::ScrollArea::vertical().auto_shrink([false,false]).id_salt("quest_list").show(ui, |ui| {
                        egui::Grid::new("quest_grid").striped(true).min_col_width(40.0).show(ui, |ui| {
                            ui.strong("#"); ui.strong("ID"); ui.strong("Title"); ui.strong("Icon"); ui.strong("Pos"); ui.strong("Deps"); ui.end_row();
                            for q in &summaries {
                                let hay = format!("{} {} {}", q.id, q.title, q.icon).to_lowercase();
                                if !filter.is_empty() && !hay.contains(&filter) { continue; }
                                let selected = self.selected_quest == Some(q.index);
                                if ui.selectable_label(selected, q.index.to_string()).clicked() {
                                    self.selected_quest = Some(q.index);
                                    self.reload_selected_quest_editor();
                                }
                                ui.monospace(&q.id);
                                ui.label(&q.title);
                                ui.label(if q.icon.is_empty() { "-" } else { &q.icon });
                                ui.label(format!("{:.1},{:.1}", q.x, q.y));
                                ui.label(if q.dependencies.is_empty() { "-".into() } else { q.dependencies.join(", ") });
                                ui.end_row();
                            }
                        });
                    });
                }
                _ => {
                    ui.label("Non-chapter file. The raw SNBT/JSON is shown in the editor on the right.");
                    ui.label("Use 'Apply to memory' then 'Save file to disk' after edits.");
                    if let Some(title) = qf.root.get_str("title") {
                        ui.label(format!("title: {}", title));
                    }
                }
            }
        });
    }

    fn ui_mods(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Mods / Icon Sources");
            ui.label(format!("{} modlist entries | {} jar files scanned", self.mod_entries.len(), self.jar_mods.len()));
            ui.checkbox(&mut self.show_jars, "Show jar scan");
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Filter:");
            ui.text_edit_singleline(&mut self.mod_filter);
        });
        ui.separator();

        let filter = self.mod_filter.to_lowercase();
        egui::ScrollArea::vertical().auto_shrink([false,false]).show(ui, |ui| {
            if !self.show_jars {
                ui.label("Mod index (merged from modlist.html + jar metadata) — grouped/deciphered by mod ID/slug:");
                ui.add_space(4.0);
                egui::Grid::new("mods_grid").striped(true).min_col_width(60.0).show(ui, |ui| {
                    ui.strong("Name"); ui.strong("Mod ID / Slug"); ui.strong("Source"); ui.strong("Items seen"); ui.strong("Version"); ui.strong("URL"); ui.end_row();
                    for m in self.mod_index.mods_filtered(&filter) {
                        ui.label(&m.name);
                        ui.monospace(&m.mod_id);
                        ui.label(format!("{:?}", m.source));
                        if m.item_count > 0 {
                            if ui.button(m.item_count.to_string()).clicked() {
                                self.selected_mod_id = Some(m.mod_id.clone());
                                self.tab = Tab::Items;
                            }
                        } else {
                            ui.label("-");
                        }
                        ui.label(m.version.as_deref().unwrap_or("-"));
                        if let Some(url) = &m.url {
                            if ui.small_button("open").clicked() { let _ = open::that(url); }
                        } else {
                            ui.label("-");
                        }
                        ui.end_row();
                    }
                });
            } else {
                ui.label("Scanned jar metadata (from mods/*.jar) — mod IDs help map items/icons to mods:");
                ui.add_space(4.0);
                egui::Grid::new("jars_grid").striped(true).min_col_width(60.0).show(ui, |ui| {
                    ui.strong("Mod ID"); ui.strong("Name"); ui.strong("Version"); ui.strong("Jar"); ui.strong("Icon"); ui.end_row();
                    for j in &self.jar_mods {
                        let name = j.name.as_deref().unwrap_or("-");
                        let mid = j.mod_id.as_deref().unwrap_or("-");
                        let hay = format!("{} {} {}", name, mid, j.jar_path.file_name().and_then(|s| s.to_str()).unwrap_or("")).to_lowercase();
                        if !filter.is_empty() && !hay.contains(&filter) { continue; }
                        ui.monospace(mid);
                        ui.label(name);
                        ui.label(j.version.as_deref().unwrap_or("-"));
                        ui.label(j.jar_path.file_name().and_then(|s| s.to_str()).unwrap_or("-"));
                        ui.label(j.icon_path.as_deref().unwrap_or("-"));
                        ui.end_row();
                    }
                });
            }
        });
    }

    fn ui_items(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Items / Groups");
            let total_items: usize = self.mod_index.items_by_mod.values().map(|s| s.len()).sum();
            ui.label(format!("{} items across {} namespaces/mod groups", total_items, self.mod_index.items_by_mod.len()));
            ui.checkbox(&mut self.group_by_namespace, "Group by namespace");
        });
        ui.separator();

        let mut mod_ids: Vec<String> = self.mod_index.items_by_mod.keys().cloned().collect();
        mod_ids.sort();

        egui::SidePanel::left("items_groups").resizable(true).default_width(280.0).show_inside(ui, |ui| {
            ui.label("Mod / namespace groups");
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink([false,false]).show(ui, |ui| {
                let mut all_selected = self.selected_mod_id.is_none();
                if ui.selectable_label(all_selected, format!("All ({})", mod_ids.len())).clicked() {
                    self.selected_mod_id = None;
                }
                for ns in &mod_ids {
                    let count = self.mod_index.items_by_mod.get(ns).map(|s| s.len()).unwrap_or(0);
                    let label = if let Some(rec) = self.mod_index.by_mod_id.get(&ns.to_lowercase()).and_then(|i| self.mod_index.mods.get(*i)) {
                        format!("{}  [{}] ({})", rec.name, ns, count)
                    } else {
                        format!("{} ({})", ns, count)
                    };
                    let selected = self.selected_mod_id.as_deref() == Some(ns.as_str());
                    if ui.selectable_label(selected, label).clicked() {
                        self.selected_mod_id = Some(ns.clone());
                    }
                }
            });
        });

        egui::CentralPanel::default().show_inside(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Filter items:");
                ui.text_edit_singleline(&mut self.item_filter);
                if let Some(sel) = &self.selected_mod_id {
                    ui.label(format!("Group: {}", sel));
                    if ui.button("Clear group").clicked() { self.selected_mod_id = None; }
                }
            });
            ui.separator();

            let filter = self.item_filter.to_lowercase();
            let show_mods: Vec<String> = if let Some(sel) = &self.selected_mod_id {
                vec![sel.clone()]
            } else {
                mod_ids.clone()
            };

            egui::ScrollArea::vertical().auto_shrink([false,false]).show(ui, |ui| {
                for ns in &show_mods {
                    let mut items = self.mod_index.items_for_mod(ns);
                    if !filter.is_empty() {
                        items.retain(|id| {
                            let name = self.mod_index.item_names.get(id).cloned().unwrap_or_default().to_lowercase();
                            id.to_lowercase().contains(&filter) || name.contains(&filter)
                        });
                    }
                    if items.is_empty() { continue; }

                    if self.group_by_namespace {
                        let header = if let Some(rec) = self.mod_index.by_mod_id.get(&ns.to_lowercase()).and_then(|i| self.mod_index.mods.get(*i)) {
                            format!("{}  [{}]  ({} items)", rec.name, ns, items.len())
                        } else {
                            format!("{}  ({} items)", ns, items.len())
                        };
                        ui.collapsing(header, |ui| {
                            egui::Grid::new(format!("items_grid_{}", ns)).striped(true).min_col_width(80.0).show(ui, |ui| {
                                ui.strong("Item ID"); ui.strong("Name (lang)"); ui.strong("Asset"); ui.end_row();
                                for id in &items {
                                    ui.monospace(id);
                                    ui.label(self.mod_index.item_names.get(id).cloned().unwrap_or_else(|| "-".into()));
                                    if let Some(paths) = self.mod_index.item_assets.get(id) {
                                        if let Some(p) = paths.first() {
                                            ui.label(p.file_name().and_then(|s| s.to_str()).unwrap_or("texture"));
                                        } else { ui.label("-"); }
                                    } else { ui.label("-"); }
                                    ui.end_row();
                                }
                            });
                        });
                    } else {
                        for id in &items {
                            let name = self.mod_index.item_names.get(id).cloned().unwrap_or_default();
                            ui.label(format!("{}{}", id, if name.is_empty() { String::new() } else { format!("  —  {}", name) }));
                        }
                    }
                }
                if show_mods.is_empty() {
                    ui.label("No item data indexed. Items are discovered from kubejs scripts, lang files, and kubejs/assets textures/models.");
                }
            });

            ui.separator();
            ui.collapsing("How item grouping works", |ui| {
                ui.label("• Scans kubejs scripts for `namespace:item_id` references.");
                ui.label("• Reads `kubejs/assets/*/lang/en_us.json` for display names.");
                ui.label("• Scans `kubejs/assets/<ns>/textures/item|block/*.png` and models for asset-backed items.");
                ui.label("• Groups by namespace/mod id and links to mod metadata from modlist/jars when available.");
                ui.label("• ProbeJS dumps (when present) can be added next for full registry/type coverage.");
            });
        });
    }
}

const SERVER_TEMPLATE: &str = r#"// __NAME__ - server script
ServerEvents.recipes((event) => {
  // Add recipes here

  // Example:
  // event.shaped('minecraft:diamond', [
  //   'AAA',
  //   'A A',
  //   'AAA'
  // ], { A: 'minecraft:dirt' });
});
"#;

const STARTUP_TEMPLATE: &str = r#"// __NAME__ - startup script
StartupEvents.registry('item', (event) => {
  // Register custom items here
  // event.create('my_custom_item').displayName('My Custom Item');
});

StartupEvents.registry('block', (event) => {
  // Register custom blocks here
});
"#;

const CLIENT_TEMPLATE: &str = r#"// __NAME__ - client script
JEIEvents.hideItems((event) => {
  // event.hide('modid:item_id');
});

ItemEvents.tooltip((event) => {
  // event.add('modid:item_id', Text.gray('Tooltip text'));
});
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

fn make_hex_id() -> String {
    // Simple random-ish hex ID (not crypto). Uses system time.
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    format!("{:016X}", (nanos as u64) ^ ((nanos >> 17) as u64) ^ 0xA5A5_5A5A_1234_5678u64)
}
