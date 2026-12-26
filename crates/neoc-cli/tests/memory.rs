//! What a script gets when the system has no more memory for it. Only Linux has a limit that a test can set.
#![cfg(target_os = "linux")]

use std::{fs, process::Command};

use tempfile::TempDir;

/// Once no more texts of this size fit, a copy of one cannot fit either. Each has a length of its own, because Luau keeps equal texts
/// only once.
const SCRIPT: &str = r#"
local str = require("@rust/std").primitive.str
local texts = {}
while true do
    local fits, text = pcall(string.rep, "x", 50_000_000 + #texts)
    if not fits then break end
    table.insert(texts, text)
end
local copied, problem = pcall(str.strip_prefix, texts[1], "")
print(#texts > 0, copied, problem)
"#;

#[test]
fn a_text_that_cannot_be_copied_is_an_error_in_the_script() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("main.luau"), SCRIPT).unwrap();
    let output = Command::new("sh")
        .args(["-c", r#"ulimit -v 1000000 && exec "$0" main.luau"#])
        .arg(env!("CARGO_BIN_EXE_neoc"))
        .env_remove("NEOC_ALLOW")
        .current_dir(&dir)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{}: {stderr}", output.status);
    assert_eq!(stdout, "true\tfalse\tnot enough memory\n");
}
