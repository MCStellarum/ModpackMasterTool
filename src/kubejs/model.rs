use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptKind {
    Startup,
    Server,
    Client,
    Asset,
    Data,
    Config,
    Other,
}

impl ScriptKind {
    pub fn label(&self) -> &'static str {
        match self {
            ScriptKind::Startup => "startup",
            ScriptKind::Server => "server",
            ScriptKind::Client => "client",
            ScriptKind::Asset => "assets",
            ScriptKind::Data => "data",
            ScriptKind::Config => "config",
            ScriptKind::Other => "other",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ScriptFile {
    pub path: PathBuf,
    pub rel: String,
    pub kind: ScriptKind,
}

#[derive(Debug, Clone, Default)]
pub struct KubeJsProject {
    pub root: PathBuf,
    pub scripts: Vec<ScriptFile>,
}
