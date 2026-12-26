//! What a script gets when the system has no more memory for it. Only Linux has a limit that a test can set.
#![cfg(target_os = "linux")]

use std::{fs, process::Command};

use tempfile::TempDir;

/// Once no more texts of this size fit, a copy of one cannot fit either. Each has a length of its own, because Luau keeps equal texts
/// only once.
const FILL_MEMORY: &str = r#"
local std = require("@rust/std")
local texts = {}
while true do
    local fits, text = pcall(string.rep, "x", 50_000_000 + #texts)
    if not fits then break end
    table.insert(texts, text)
end
"#;

#[test]
fn a_result_that_cannot_be_copied_is_an_error_in_the_script() {
    assert_eq!(
        printed_with_full_memory("print(pcall(std.primitive.str.strip_prefix, texts[1], ''))"),
        "false\tstrip_prefix: not enough memory\n"
    );
}

#[test]
fn a_text_that_a_map_cannot_copy_is_an_error_in_the_script() {
    let script =
        "local map = std.collections.BTreeMap.new() print(pcall(map.insert, map, 1, texts[1]))";
    assert_eq!(
        printed_with_full_memory(script),
        "false\tnot enough memory\n"
    );
}

fn printed_with_full_memory(script: &str) -> String {
    let dir = TempDir::new().unwrap();
    let script = format!("{FILL_MEMORY}{script}");
    fs::write(dir.path().join("main.luau"), script).unwrap();
    let output = Command::new("sh")
        .args(["-c", r#"ulimit -v 1000000 && exec "$0" -A main.luau"#])
        .arg(env!("CARGO_BIN_EXE_neoc"))
        .env_remove("NEOC_ALLOW")
        .current_dir(&dir)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{}: {stderr}", output.status);
    String::from_utf8(output.stdout).unwrap()
}
