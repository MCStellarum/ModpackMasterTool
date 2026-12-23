use anyhow::{anyhow, Context, Result};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct LspDiagnostic {
    pub line: usize, // 1-based
    pub level: &'static str,
    pub message: String,
    pub source: String,
}

#[derive(Debug, Clone)]
pub enum LspEvent {
    Status(String),
    Diagnostics { uri: String, items: Vec<LspDiagnostic> },
    Error(String),
}

#[derive(Debug)]
pub struct LspClient {
    child: Child,
    stdin: Arc<Mutex<ChildStdin>>,
    next_id: i64,
    pending: Arc<Mutex<HashMap<i64, Sender<Value>>>>,
    root_uri: String,
    pub command: String,
}

impl LspClient {
    pub fn spawn(command_line: &str, root: &Path, tx: Sender<LspEvent>) -> Result<Self> {
        let mut parts = shell_words(command_line);
        if parts.is_empty() {
            return Err(anyhow!("LSP command is empty"));
        }
        let prog = parts.remove(0);
        let mut cmd = Command::new(&prog);
        cmd.args(&parts)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .current_dir(root);

        let mut child = cmd.spawn().with_context(|| format!("Failed to start LSP server: {}", command_line))?;
        let stdin = child.stdin.take().ok_or_else(|| anyhow!("LSP stdin unavailable"))?;
        let stdout = child.stdout.take().ok_or_else(|| anyhow!("LSP stdout unavailable"))?;
        let stderr = child.stderr.take();

        let stdin = Arc::new(Mutex::new(stdin));
        let pending: Arc<Mutex<HashMap<i64, Sender<Value>>>> = Arc::new(Mutex::new(HashMap::new()));
        let root_uri = path_to_file_uri(root);

        // stdout reader thread
        {
            let tx = tx.clone();
            let pending = pending.clone();
            thread::spawn(move || {
                if let Err(e) = read_loop(stdout, tx.clone(), pending) {
                    let _ = tx.send(LspEvent::Error(format!("LSP read loop ended: {e:#}")));
                }
            });
        }
        // stderr thread
        if let Some(stderr) = stderr {
            let tx = tx.clone();
            thread::spawn(move || {
                let mut r = BufReader::new(stderr);
                let mut line = String::new();
                loop {
                    line.clear();
                    match r.read_line(&mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            let msg = line.trim().to_string();
                            if !msg.is_empty() {
                                let _ = tx.send(LspEvent::Status(format!("LSP stderr: {}", truncate(&msg, 200))));
                            }
                        }
                    }
                }
            });
        }

        let mut client = Self {
            child,
            stdin,
            next_id: 1,
            pending,
            root_uri: root_uri.clone(),
            command: command_line.to_string(),
        };

        // initialize
        let init_params = json!({
            "processId": std::process::id(),
            "rootUri": root_uri,
            "rootPath": root.display().to_string(),
            "capabilities": {
                "textDocument": {
                    "synchronization": { "didSave": true, "dynamicRegistration": false },
                    "publishDiagnostics": { "relatedInformation": true },
                    "completion": { "completionItem": { "snippetSupport": false } },
                    "hover": { "contentFormat": ["plaintext", "markdown"] }
                },
                "workspace": { "workspaceFolders": true }
            },
            "workspaceFolders": [{"uri": root_uri, "name": root.file_name().and_then(|s| s.to_str()).unwrap_or("workspace")}],
            "clientInfo": {"name": "PackBench", "version": env!("CARGO_PKG_VERSION")}
        });
        let _init_result = client.request("initialize", init_params, Duration::from_secs(10))?;
        client.notify("initialized", json!({}))?;
        let _ = tx.send(LspEvent::Status("LSP initialized".into()));

        Ok(client)
    }

    pub fn notify(&mut self, method: &str, params: Value) -> Result<()> {
        let msg = json!({"jsonrpc":"2.0","method":method,"params":params});
        send_message(&self.stdin, &msg)
    }

    pub fn request(&mut self, method: &str, params: Value, timeout: Duration) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let (tx, rx) = mpsc::channel();
        self.pending.lock().unwrap().insert(id, tx);
        let msg = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
        send_message(&self.stdin, &msg)?;
        match rx.recv_timeout(timeout) {
            Ok(v) => {
                if let Some(err) = v.get("error") {
                    return Err(anyhow!("LSP error: {}", err));
                }
                Ok(v.get("result").cloned().unwrap_or(Value::Null))
            }
            Err(_) => {
                self.pending.lock().unwrap().remove(&id);
                Err(anyhow!("LSP request timed out: {}", method))
            }
        }
    }

    pub fn did_open(&mut self, path: &Path, text: &str) -> Result<()> {
        let uri = path_to_file_uri(path);
        let language_id = language_id_for_path(path).unwrap_or("javascript").to_string();
        self.notify("textDocument/didOpen", json!({
            "textDocument": {
                "uri": uri,
                "languageId": language_id,
                "version": 1,
                "text": text
            }
        }))
    }

    pub fn did_change(&mut self, path: &Path, text: &str, version: i32) -> Result<()> {
        let uri = path_to_file_uri(path);
        self.notify("textDocument/didChange", json!({
            "textDocument": { "uri": uri, "version": version },
            "contentChanges": [ { "text": text } ]
        }))
    }

    pub fn did_save(&mut self, path: &Path, text: &str) -> Result<()> {
        let uri = path_to_file_uri(path);
        self.notify("textDocument/didSave", json!({
            "textDocument": { "uri": uri },
            "text": text
        }))
    }

    pub fn did_close(&mut self, path: &Path) -> Result<()> {
        let uri = path_to_file_uri(path);
        self.notify("textDocument/didClose", json!({
            "textDocument": { "uri": uri }
        }))
    }

    pub fn shutdown(&mut self) {
        let _ = self.request("shutdown", Value::Null, Duration::from_secs(2));
        let _ = self.notify("exit", Value::Null);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for LspClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn send_message(stdin: &Arc<Mutex<ChildStdin>>, msg: &Value) -> Result<()> {
    let body = serde_json::to_vec(msg)?;
    let header = format!("Content-Length: {}\r\n\r\n", body.len());
    let mut guard = stdin.lock().map_err(|_| anyhow!("LSP stdin lock poisoned"))?;
    guard.write_all(header.as_bytes())?;
    guard.write_all(&body)?;
    guard.flush()?;
    Ok(())
}

fn read_loop(stdout: std::process::ChildStdout, tx: Sender<LspEvent>, pending: Arc<Mutex<HashMap<i64, Sender<Value>>>>) -> Result<()> {
    let mut reader = BufReader::new(stdout);
    loop {
        let msg = match read_message(&mut reader) {
            Ok(Some(v)) => v,
            Ok(None) => break,
            Err(e) => return Err(e),
        };

        // Response
        if let Some(id) = msg.get("id").and_then(|v| v.as_i64()) {
            if msg.get("method").is_none() {
                if let Some(sender) = pending.lock().unwrap().remove(&id) {
                    let _ = sender.send(msg.clone());
                }
                continue;
            }
        }

        // Notification / server request
        if let Some(method) = msg.get("method").and_then(|v| v.as_str()) {
            match method {
                "textDocument/publishDiagnostics" => {
                    if let Some(params) = msg.get("params") {
                        let uri = params.get("uri").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        let items = parse_diagnostics(params.get("diagnostics"));
                        let _ = tx.send(LspEvent::Diagnostics { uri, items });
                    }
                }
                "window/logMessage" | "window/showMessage" => {
                    if let Some(params) = msg.get("params") {
                        let m = params.get("message").and_then(|v| v.as_str()).unwrap_or("");
                        if !m.is_empty() {
                            let _ = tx.send(LspEvent::Status(format!("LSP: {}", truncate(m, 200))));
                        }
                    }
                }
                _ => {
                    // Ignore other server->client requests/notifications for now.
                }
            }
        }
    }
    Ok(())
}

fn read_message(reader: &mut BufReader<std::process::ChildStdout>) -> Result<Option<Value>> {
    let mut content_length: Option<usize> = None;
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            return Ok(None);
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        let lower = trimmed.to_ascii_lowercase();
        if let Some(v) = lower.strip_prefix("content-length:") {
            content_length = v.trim().parse::<usize>().ok();
        }
    }
    let len = content_length.ok_or_else(|| anyhow!("Missing Content-Length header from LSP server"))?;
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf)?;
    let v: Value = serde_json::from_slice(&buf).context("Invalid JSON from LSP server")?;
    Ok(Some(v))
}

fn parse_diagnostics(value: Option<&Value>) -> Vec<LspDiagnostic> {
    let mut out = Vec::new();
    let Some(arr) = value.and_then(|v| v.as_array()) else { return out; };
    for d in arr {
        let line = d.get("range")
            .and_then(|r| r.get("start"))
            .and_then(|s| s.get("line"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as usize + 1;
        let severity = d.get("severity").and_then(|v| v.as_u64()).unwrap_or(1);
        let level = match severity {
            1 => "error",
            2 => "warn",
            3 => "info",
            _ => "hint",
        };
        let message = d.get("message").and_then(|v| v.as_str()).unwrap_or("(diagnostic)").to_string();
        let source = d.get("source").and_then(|v| v.as_str()).unwrap_or("lsp").to_string();
        out.push(LspDiagnostic { line, level, message, source });
    }
    out
}

pub fn path_to_file_uri(path: &Path) -> String {
    let abs = if path.is_absolute() { path.to_path_buf() } else { std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")).join(path) };
    let s = abs.to_string_lossy().replace('\\', "/");
    let mut out = String::from("file://");
    // Ensure leading slash for unix paths
    if !s.starts_with('/') {
        out.push('/');
    }
    // percent-encode minimal set
    for ch in s.chars() {
        match ch {
            'A'..='Z' | 'a'..='z' | '0'..='9' | '/' | ':' | '-' | '_' | '.' | '~' => out.push(ch),
            ' ' => out.push_str("%20"),
            _ => {
                let mut buf = [0u8; 4];
                for b in ch.encode_utf8(&mut buf).as_bytes() {
                    out.push_str(&format!("%{:02X}", b));
                }
            }
        }
    }
    out
}

pub fn language_id_for_path(path: &Path) -> Option<&'static str> {
    match path.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase().as_str() {
        "js" | "mjs" | "cjs" => Some("javascript"),
        "ts" | "mts" | "cts" => Some("typescript"),
        "json" => Some("json"),
        _ => None,
    }
}

fn shell_words(s: &str) -> Vec<String> {
    // Minimal shell-like split supporting quotes.
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = s.chars().peekable();
    let mut quote: Option<char> = None;
    while let Some(ch) = chars.next() {
        match quote {
            Some(q) => {
                if ch == q { quote = None; }
                else if ch == '\\' && q == '"' {
                    if let Some(n) = chars.next() { cur.push(n); } else { cur.push('\\'); }
                } else {
                    cur.push(ch);
                }
            }
            None => {
                if ch.is_whitespace() {
                    if !cur.is_empty() { out.push(std::mem::take(&mut cur)); }
                } else if ch == '"' || ch == '\'' {
                    quote = Some(ch);
                } else if ch == '\\' {
                    if let Some(n) = chars.next() { cur.push(n); } else { cur.push('\\'); }
                } else {
                    cur.push(ch);
                }
            }
        }
    }
    if !cur.is_empty() { out.push(cur); }
    out
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max { return s.to_string(); }
    let mut out: String = s.chars().take(max).collect();
    out.push_str("...");
    out
}
