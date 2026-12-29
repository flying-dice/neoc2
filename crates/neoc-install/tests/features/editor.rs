//! Asks `luau-lsp` what an editor shows, by the Language Server Protocol.

use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};

use serde_json::{Value, json};

const LONGEST_WAIT: Duration = Duration::from_secs(60);
/// Where a script is that is not saved.
const UNSAVED: &str = "cursor.luau";

/// The language server of one project, as an editor has it. It ends when this is dropped.
pub struct Editor {
    server: Child,
    input: ChildStdin,
    messages: Receiver<Value>,
    /// The URI of the project.
    project: String,
    requests: u64,
}

impl Editor {
    /// `home` is the home folder that the server sees.
    pub fn open(project: &Path, home: &Path) -> Self {
        let mut server = Command::new("luau-lsp")
            .arg("lsp")
            .current_dir(project)
            .env("HOME", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap_or_else(|error| {
                panic!("cannot start luau-lsp, which .devcontainer/install-luau-lsp.sh installs: {error}")
            });
        let input = server.stdin.take().unwrap();
        let mut output = BufReader::new(server.stdout.take().unwrap());
        let (sender, messages) = mpsc::channel();
        thread::spawn(move || {
            while let Some(message) = read_message(&mut output) {
                if sender.send(message).is_err() {
                    break;
                }
            }
        });
        let project = format!("file://{}", project.to_str().unwrap());
        let mut editor = Self {
            server,
            input,
            messages,
            project,
            requests: 0,
        };
        editor.initialize();
        editor
    }

    /// What can follow at the cursor.
    pub fn completions(&mut self, script: &str) -> Vec<String> {
        let answer = self.ask_at_cursor("textDocument/completion", script);
        let items = answer.get("items").unwrap_or(&answer);
        let items = items.as_array().expect("no list of completions");
        items.iter().map(|item| text_in(&item["label"])).collect()
    }

    /// The explanation of what the cursor is on.
    pub fn hover(&mut self, script: &str) -> String {
        let answer = self.ask_at_cursor("textDocument/hover", script);
        text_in(&answer["contents"]["value"])
    }

    /// The signature of the call around the cursor.
    pub fn signature(&mut self, script: &str) -> String {
        let answer = self.ask_at_cursor("textDocument/signatureHelp", script);
        let active = answer["activeSignature"].as_u64().unwrap_or(0);
        let active = usize::try_from(active).unwrap();
        text_in(&answer["signatures"][active]["label"])
    }

    /// The errors in a file of the project, each with its line. Warnings of the lints are left out.
    pub fn errors(&mut self, file: &str, text: &str) -> Vec<(u64, String)> {
        let document = self.open_document(file, text);
        let answer = self.request(
            "textDocument/diagnostic",
            json!({ "textDocument": document }),
        );
        let items = answer["items"].as_array().expect("no diagnostics");
        items
            .iter()
            .filter(|item| item["severity"] == 1)
            .map(|item| {
                let line = item["range"]["start"]["line"].as_u64().unwrap() + 1;
                (line, text_in(&item["message"]))
            })
            .collect()
    }

    /// The cursor is the `|` in the script.
    fn ask_at_cursor(&mut self, method: &str, script: &str) -> Value {
        // So that a position in bytes is one in UTF-16, which the protocol counts in.
        assert!(script.is_ascii(), "{script}");
        let parts: Vec<_> = script.split('|').collect();
        let [before, after] = parts[..] else {
            panic!("not one cursor in: {script}");
        };
        let line = before.matches('\n').count();
        let character = before.len() - before.rfind('\n').map_or(0, |end| end + 1);
        let document = self.open_document(UNSAVED, &[before, after].concat());
        let position = json!({ "line": line, "character": character });
        self.request(
            method,
            json!({ "textDocument": document, "position": position }),
        )
    }

    /// Returns what names the document in requests.
    fn open_document(&mut self, file: &str, text: &str) -> Value {
        let uri = format!("{}/{file}", self.project);
        let document = json!({ "uri": uri, "languageId": "luau", "version": 1, "text": text });
        self.notify("textDocument/didOpen", json!({ "textDocument": document }));
        json!({ "uri": uri })
    }

    fn initialize(&mut self) {
        let parameters = json!({
            "processId": null,
            "rootUri": self.project,
            "workspaceFolders": [{ "uri": self.project, "name": "project" }],
            "capabilities": {
                "workspace": { "configuration": true },
                "textDocument": { "diagnostic": {} },
            },
        });
        self.request("initialize", parameters);
        self.notify("initialized", json!({}));
        // The server asks for the settings. Nothing before that is answered with them.
        while self.receive()["method"] != "workspace/configuration" {}
    }

    fn request(&mut self, method: &str, parameters: Value) -> Value {
        self.requests += 1;
        let id = self.requests;
        self.send(json!({ "id": id, "method": method, "params": parameters }));
        loop {
            let mut message = self.receive();
            if message.get("method").is_none() && message["id"] == id {
                assert!(message.get("error").is_none(), "{method}: {message}");
                return message["result"].take();
            }
        }
    }

    fn notify(&mut self, method: &str, parameters: Value) {
        self.send(json!({ "method": method, "params": parameters }));
    }

    /// The next message of the server. Answers it if it is a request.
    fn receive(&mut self) -> Value {
        let message = self
            .messages
            .recv_timeout(LONGEST_WAIT)
            .unwrap_or_else(|error| panic!("luau-lsp does not answer: {error}"));
        if let (Some(id), Some(method)) = (message.get("id"), message.get("method")) {
            let result = if method == "workspace/configuration" {
                let settings = json!({
                    "platform": { "type": "standard" },
                    "completion": { "imports": { "enabled": false } },
                });
                let items = message["params"]["items"].as_array().unwrap();
                Value::Array(vec![settings; items.len()])
            } else {
                Value::Null
            };
            self.send(json!({ "id": id, "result": result }));
        }
        message
    }

    fn send(&mut self, mut message: Value) {
        message["jsonrpc"] = "2.0".into();
        let body = message.to_string();
        write!(self.input, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        self.input.flush().unwrap();
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

/// `None` when the server has ended.
fn read_message(output: &mut impl BufRead) -> Option<Value> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if output.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some(value) = line.strip_prefix("Content-Length:") {
            length = value.trim().parse().ok();
        }
    }
    let mut body = vec![0; length?];
    output.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

fn text_in(value: &Value) -> String {
    value.as_str().expect("the answer has no text").to_owned()
}
