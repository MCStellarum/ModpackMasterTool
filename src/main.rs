mod app;
mod code_editor;
mod instances;
mod kubejs;
mod modpack;
mod quests;
mod util;

use anyhow::Result;
use clap::Parser;
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(name = "packbench", version, about = "KubeJS + FTBQuests helper for Minecraft modpacks")]
struct Args {
    /// Path to the modpack instance or minecraft folder
    #[arg(long)]
    modpack: Option<PathBuf>,

    /// Scan the modpack and print a summary (no GUI)
    #[arg(long)]
    scan: bool,

    /// List quest chapters (no GUI). Requires --modpack.
    #[arg(long)]
    list_quests: bool,

    /// List KubeJS scripts (no GUI). Requires --modpack.
    #[arg(long)]
    list_scripts: bool,

    /// List mods from modlist.html/jars (no GUI). Requires --modpack.
    #[arg(long)]
    list_mods: bool,
}

fn main() -> Result<()> {
    let args = Args::parse();

    if args.scan || args.list_quests || args.list_scripts || args.list_mods {
        let path = args.modpack.clone().unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        let mp = modpack::Modpack::discover(&path)?;
        println!("{}", mp.summary());
        println!();

        if args.scan || args.list_scripts {
            if let Some(kube) = &mp.kubejs {
                let proj = kubejs::scan::scan_kubejs(kube)?;
                println!("KubeJS scripts/assets: {}", proj.scripts.len());
                let mut by_kind: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
                for s in &proj.scripts {
                    *by_kind.entry(s.kind.label().to_string()).or_default() += 1;
                }
                for (k, v) in &by_kind { println!("  {}: {}", k, v); }
                if args.list_scripts {
                    for s in proj.scripts.iter().take(60) {
                        println!("  - [{}] {}", s.kind.label(), s.rel);
                    }
                    if proj.scripts.len() > 60 { println!("  ... ({} more)", proj.scripts.len() - 60); }
                }
            } else {
                println!("KubeJS: not found");
            }
            println!();
        }

        if args.scan || args.list_quests {
            if let Some(qdir) = &mp.ftbquests {
                let files = quests::loader::load_quests_dir(qdir)?;
                let chapters: Vec<_> = files.iter().filter(|f| f.kind == quests::model::QuestFileKind::Chapter).collect();
                let total_quests: usize = chapters.iter().map(|c| c.quest_count()).sum();
                println!("FTBQuests files: {} ({} chapters, {} quests total)", files.len(), chapters.len(), total_quests);
                if args.list_quests {
                    for c in chapters.iter().take(40) {
                        println!("  - {} ({} quests)", c.file_name(), c.quest_count());
                    }
                    if chapters.len() > 40 { println!("  ... ({} more chapters)", chapters.len() - 40); }
                }
            } else {
                println!("FTBQuests: not found");
            }
            println!();
        }

        if args.scan || args.list_mods {
            if let Some(html) = &mp.modlist_html {
                match modpack::modlist::parse_modlist_html(html) {
                    Ok(mods) => {
                        println!("Modlist entries: {}", mods.len());
                        if args.list_mods {
                            for m in mods.iter().take(30) {
                                println!("  - {}{}", m.name, m.slug.as_ref().map(|s| format!(" [{}]", s)).unwrap_or_default());
                            }
                            if mods.len() > 30 { println!("  ... ({} more)", mods.len() - 30); }
                        }
                    }
                    Err(e) => println!("Modlist parse error: {e}"),
                }
            } else {
                println!("Modlist HTML: not found");
            }
            if let Some(mods_dir) = &mp.mods_dir {
                match modpack::jar::scan_mods_dir(mods_dir) {
                    Ok(jars) => println!("Jar mods scanned: {}", jars.len()),
                    Err(e) => println!("Jar scan error: {e}"),
                }
            }
        }

        return Ok(());
    }

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1400.0, 900.0])
            .with_min_inner_size([1000.0, 700.0])
            .with_title("PackBench - KubeJS & FTBQuests Workbench"),
        ..Default::default()
    };

    let modpack_path = args.modpack;
    eframe::run_native(
        "PackBench",
        native_options,
        Box::new(move |cc| {
            egui_extras::install_image_loaders(&cc.egui_ctx);
            Ok(Box::new(app::PackBenchApp::new(cc, modpack_path)))
        }),
    )
    .map_err(|e| anyhow::anyhow!("eframe error: {e}"))?;

    Ok(())
}
