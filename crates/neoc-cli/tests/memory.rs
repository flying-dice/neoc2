//! What a script gets when the system has no more memory for it. Only Linux has a limit that a test can set.
#![cfg(target_os = "linux")]

mod example_library;

use std::{fs, process::Command};

use tempfile::TempDir;

/// Once no more texts of this size fit, a copy of one cannot fit either. Each has a length of its own, because Luau keeps equal texts
/// only once. `pears` is loaded before that.
const FILL_MEMORY: &str = r#"
local pears = require("./pears/native")
local texts = {}
while true do
    local fits, text = pcall(string.rep, "x ", 5_000_000 + #texts)
    if not fits then break end
    table.insert(texts, text)
end
"#;

/// The second result is nearly all of the argument, for which the module needs no memory of its own.
#[test]
fn a_result_that_cannot_be_copied_is_an_error_in_the_script() {
    assert_eq!(
        printed_with_full_memory("print(pcall(pears.split, texts[1]))"),
        "false\tnot enough memory\n"
    );
}

/// The library `stock` makes sure that there is room, where Rust would end the program.
#[test]
fn an_object_that_cannot_grow_is_an_error_in_the_script() {
    let script = r#"
local prices = require("./stock/native").open()
local fits, problem = pcall(function()
    for number = 1, math.huge do prices:set(number, number) end
end)
print(fits, string.find(problem, "not enough memory") ~= nil, prices:get(1000) == 1000)
"#;
    assert_eq!(printed_with(120_000, script), "false\ttrue\ttrue\n");
}

/// With room for more and more copies of its error, until there is room for all that are needed.
#[test]
fn the_long_error_of_a_module_does_not_end_the_program() {
    const MEMORY: u32 = 300_000;
    const FILL: &str = r#"
local texts = {}
while #texts < MOST do
    local fits, text = pcall(string.rep, "x", 5_000_000 + #texts)
    if not fits then break end
    table.insert(texts, text)
end
"#;

    // Not by the script, so that nothing but its texts takes memory there.
    let dir = TempDir::new().unwrap();
    let module = "error(string.rep('x', 20_000_000), 0)";
    fs::write(dir.path().join("fails.luau"), module).unwrap();

    let fill = |most: &str| FILL.replace("MOST", most);
    let count = printed_in(
        &dir,
        MEMORY,
        &format!("{} print(#texts)", fill("math.huge")),
    );
    let count: usize = count.trim().parse().unwrap();
    let fails = |room: usize| {
        let fill = fill(&count.saturating_sub(room).to_string());
        let script = format!("{fill} print(#select(2, pcall(require, './fails')) > 20_000_000)");
        printed_in(&dir, MEMORY, &script)
    };
    let printed: Vec<_> = (0..count).step_by(2).map(fails).collect();
    assert_eq!(printed.first().unwrap(), "false\n");
    assert_eq!(printed.last().unwrap(), "true\n");
}

fn printed_with_full_memory(script: &str) -> String {
    printed_with(200_000, &format!("{FILL_MEMORY}{script}"))
}

/// The memory is in kilobytes.
fn printed_with(memory: u32, script: &str) -> String {
    let dir = TempDir::new().unwrap();
    for example in ["pears", "stock"] {
        example_library::write_native_module(&dir.path().join(example), example);
    }
    printed_in(&dir, memory, script)
}

fn printed_in(dir: &TempDir, memory: u32, script: &str) -> String {
    fs::write(dir.path().join("main.luau"), script).unwrap();
    let command = format!(r#"ulimit -v {memory} && exec "$0" -A main.luau"#);
    let output = Command::new("sh")
        .args(["-c", &command])
        .arg(env!("CARGO_BIN_EXE_neoc"))
        .env_remove("NEOC_ALLOW")
        .current_dir(dir)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{}: {stderr}", output.status);
    String::from_utf8(output.stdout).unwrap()
}
