// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! The Phosphor bus: JSON lines over `$XDG_RUNTIME_DIR/phosphor-read.sock`,
//! mode 0600, off by default.
//!
//! Requests: `{"id": 1, "tool": "fields", "args": {...}}`
//! Replies:  `{"id": 1, "ok": true, "result": ...}` or `{"id": 1, "ok": false, "error": "..."}`
//! Events Read pushes to every client: `{"event": "explain_request", ...}`
//!
//! Phosphor only proposes. Anything that changes the document (`propose_fill`)
//! or the screen (`open`, `show_answer`) waits for the user in a preview.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

pub struct Request {
    pub tool: String,
    pub args: Value,
    /// Send exactly one reply (the whole JSON object minus the id).
    pub reply: std::sync::mpsc::Sender<Value>,
}

pub fn socket_path() -> PathBuf {
    // Only for showing where it would be; start() insists on the real thing.
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("phosphor-read.sock")
}

/// Connected clients, by number, so each can be dropped when it hangs up.
type Clients = Arc<Mutex<std::collections::HashMap<u64, UnixStream>>>;

/// Longest request line we'll read.
const MAX_LINE: u64 = 1 << 20;

pub struct Bus {
    stop: Arc<AtomicBool>,
    clients: Clients,
    path: PathBuf,
}

impl Bus {
    /// Start listening. Requests arrive on `tx` for the main thread to answer.
    pub fn start(tx: async_channel::Sender<Request>) -> Result<Bus, String> {
        // Without a private runtime folder the socket would sit in /tmp, where
        // another account could get there first.
        if std::env::var_os("XDG_RUNTIME_DIR").is_none() {
            return Err(
                "Phosphor Link needs a normal desktop session (XDG_RUNTIME_DIR isn't set).".into(),
            );
        }
        let path = socket_path();
        if path.exists() {
            if UnixStream::connect(&path).is_ok() {
                return Err("Another Phosphor Read already has the bus open.".into());
            }
            let _ = std::fs::remove_file(&path);
        }
        // Create with a tight umask so there is no window where the socket is
        // reachable by others, then pin the mode.
        let old = unsafe { libc_umask(0o177) };
        let bound = UnixListener::bind(&path);
        unsafe { libc_umask(old) };
        let listener = bound.map_err(|e| format!("Couldn't open the bus socket: {e}"))?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let stop = Arc::new(AtomicBool::new(false));
        let clients: Clients = Arc::default();
        {
            let stop = stop.clone();
            let clients = clients.clone();
            std::thread::spawn(move || {
                let mut next = 0u64;
                while !stop.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((s, _)) => {
                            let _ = s.set_nonblocking(false);
                            // A client that stops reading must not be able to
                            // hold up the window that writes to it.
                            let _ =
                                s.set_write_timeout(Some(std::time::Duration::from_millis(500)));
                            next += 1;
                            let id = next;
                            if let Ok(c) = s.try_clone() {
                                clients.lock().unwrap().insert(id, c);
                            }
                            let tx = tx.clone();
                            let clients = clients.clone();
                            std::thread::spawn(move || {
                                serve(s, tx);
                                clients.lock().unwrap().remove(&id);
                            });
                        }
                        Err(_) => std::thread::sleep(std::time::Duration::from_millis(120)),
                    }
                }
            });
        }
        Ok(Bus {
            stop,
            clients,
            path,
        })
    }

    pub fn has_clients(&self) -> bool {
        !self.clients.lock().unwrap().is_empty()
    }

    /// Push an event line to every connected client.
    pub fn broadcast(&self, event: &Value) {
        let line = format!("{event}\n");
        let mut c = self.clients.lock().unwrap();
        c.retain(|_, s| s.write_all(line.as_bytes()).is_ok());
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for s in self.clients.lock().unwrap().values() {
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

unsafe extern "C" {
    #[link_name = "umask"]
    fn libc_umask(mask: u32) -> u32;
}

fn serve(stream: UnixStream, tx: async_channel::Sender<Request>) {
    let Ok(mut out) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(stream);
    // One write per line, so replies and events can't land inside each other.
    let mut say = move |v: &Value| out.write_all(format!("{v}\n").as_bytes()).is_ok();
    loop {
        let mut line = String::new();
        match std::io::Read::take(&mut reader, MAX_LINE).read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if line.trim().is_empty() {
            continue;
        }
        if line.len() as u64 >= MAX_LINE {
            say(&json!({"ok": false, "error": "request too large"}));
            break;
        }
        let v: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                say(&json!({"ok": false, "error": format!("bad JSON: {e}")}));
                continue;
            }
        };
        let id = v.get("id").cloned().unwrap_or(Value::Null);
        let tool = v
            .get("tool")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let args = v.get("args").cloned().unwrap_or(json!({}));
        let (rtx, rrx) = std::sync::mpsc::channel();
        if tx
            .send_blocking(Request {
                tool,
                args,
                reply: rtx,
            })
            .is_err()
        {
            break;
        }
        // Proposals wait for the user; no timeout here on purpose.
        let mut reply = rrx
            .recv()
            .unwrap_or_else(|_| json!({"ok": false, "error": "Read closed"}));
        if let Some(o) = reply.as_object_mut() {
            o.insert("id".into(), id);
        }
        if !say(&reply) {
            break;
        }
    }
}

pub fn ok(result: Value) -> Value {
    json!({"ok": true, "result": result})
}

pub fn err(msg: impl Into<String>) -> Value {
    json!({"ok": false, "error": msg.into()})
}

/// OpenAI-style function definitions, printed by `--tool-schema`.
pub fn tool_schema() -> Value {
    let f = |name: &str, desc: &str, params: Value| json!({"type": "function", "function": {"name": name, "description": desc, "parameters": params}});
    let none = json!({"type": "object", "properties": {}});
    json!([
        f(
            "open",
            "Ask Phosphor Read to open a local PDF. The user approves first.",
            json!({"type": "object", "properties": {"path": {"type": "string", "description": "Absolute path to a .pdf file"}}, "required": ["path"]})
        ),
        f(
            "text",
            "Text of one page of the open PDF (1-based page number). Cite the page in any answer.",
            json!({"type": "object", "properties": {"page": {"type": "integer", "minimum": 1}}, "required": ["page"]})
        ),
        f(
            "summarise_request",
            "The open PDF's text split into page-tagged chunks for summarising. Answers must cite page numbers.",
            json!({"type": "object", "properties": {"max_chars": {"type": "integer", "description": "Stop after this many characters (default 60000)"}}})
        ),
        f(
            "fields",
            "Form fields in the open PDF: id, page, name, label, type, current value, and the autofill profile keys available. Values from the user's profile are not included.",
            none.clone()
        ),
        f(
            "propose_fill",
            "Suggest which form field takes which saved-profile entry. You never supply values: Read looks them up in the user's active autofill profile and shows a preview the user must approve.",
            json!({"type": "object", "properties": {
              "fills": {"type": "array", "items": {"type": "object", "properties": {
                  "field_id": {"type": "integer"},
                  "profile_key": {"type": "string", "description": "One of the keys listed by `fields`"}},
                  "required": ["field_id", "profile_key"]}},
              "reason": {"type": "string"}},
              "required": ["fills"]})
        ),
        f(
            "show_answer",
            "Show the user an AI answer about the open PDF, labelled as AI output, with the page it came from.",
            json!({"type": "object", "properties": {"text": {"type": "string"}, "page": {"type": "integer", "minimum": 1}}, "required": ["text"]})
        ),
    ])
}

#[cfg(test)]
mod tests {
    #[test]
    fn schema_lists_the_handoff_tools() {
        let s = super::tool_schema();
        let names: Vec<&str> = s
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["function"]["name"].as_str().unwrap())
            .collect();
        for n in [
            "open",
            "text",
            "summarise_request",
            "fields",
            "propose_fill",
        ] {
            assert!(names.contains(&n), "{n}");
        }
    }
}
