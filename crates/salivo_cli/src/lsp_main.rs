#![allow(
// SPDX-License-Identifier: FSL-1.1-Apache-2.0
    dead_code,
    unused_variables,
    unused_assignments,
    clippy::enum_variant_names,
    clippy::io_other_error,
    clippy::if_same_then_else,
    clippy::unnecessary_map_or,
    clippy::needless_borrows_for_generic_args,
    clippy::manual_strip
)]

use serde_json::Value;
use std::io::{self, BufRead, Read, Write};

mod diagnostics;
mod formatter;
mod linter;
mod lsp;
mod pipeline;

fn read_message<R: BufRead + Read>(reader: &mut R) -> Option<Value> {
    loop {
        let mut length: usize = 0;
        let mut line = String::new();
        loop {
            line.clear();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                return None;
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                break;
            }
            if let Some(len_str) = trimmed.strip_prefix("Content-Length:") {
                length = len_str.trim().parse().unwrap_or(0);
            }
        }
        if length == 0 {
            continue;
        }
        let mut buffer = vec![0u8; length];
        reader.read_exact(&mut buffer).ok()?;
        if let Some(v) = String::from_utf8(buffer)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
        {
            return Some(v);
        }
    }
}

fn main() {
    let mut server = lsp::LspServer::new();
    let mut stdout = io::stdout();
    // A reader thread lets the main loop wake on the debounce deadline.
    let (tx, rx) = std::sync::mpsc::channel::<Option<Value>>();
    std::thread::spawn(move || {
        let stdin = io::stdin();
        let mut reader = stdin.lock();
        loop {
            let m = read_message(&mut reader);
            let eof = m.is_none();
            if tx.send(m).is_err() || eof {
                return;
            }
        }
    });

    loop {
        let msg = match server.next_diagnostics_deadline() {
            Some(d) => {
                match rx.recv_timeout(d.saturating_duration_since(std::time::Instant::now())) {
                    Ok(m) => m,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        for n in server.take_due_diagnostics() {
                            send_response(&mut stdout, &n);
                        }
                        continue;
                    }
                    Err(_) => return,
                }
            }
            None => match rx.recv() {
                Ok(m) => m,
                Err(_) => return,
            },
        };
        let Some(msg) = msg else { return };

        if let Some(id) = msg.get("id").cloned() {
            if let Some(method) = msg.get("method").and_then(|m| m.as_str()) {
                let params = msg.get("params").cloned().unwrap_or(Value::Null);
                let resp = server.handle_request(id, method, params);
                send_response(&mut stdout, &resp);
            }
        } else if let Some(method) = msg.get("method").and_then(|m| m.as_str()) {
            let params = msg.get("params").cloned().unwrap_or(Value::Null);
            if let Some(notif) = server.handle_notification(method, params) {
                send_response(&mut stdout, &notif);
            }
            if method == "exit" {
                break;
            }
        }
    }
}

fn send_response<W: Write>(out: &mut W, resp: &Value) {
    let json_str = serde_json::to_string(resp).unwrap_or_default();
    let header = format!("Content-Length: {}\r\n\r\n", json_str.len());
    let _ = out.write_all(header.as_bytes());
    let _ = out.write_all(json_str.as_bytes());
    let _ = out.flush();
}
