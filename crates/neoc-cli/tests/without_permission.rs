//! Pins what scripts get of Lute and of Rust's standard library without a permission, so that a new Rust adds nothing unseen.

use std::{env, fs, path::Path, process::Command};

use tempfile::TempDir;

const LIST: &str = "tests/without-permission.txt";

/// A loop over a module only finds what needs no permission. Prints one line for each module.
const SCRIPT: &str = r#"
local function walk(module, path)
    local functions, inside = {}, {}
    for name, value in module do
        if type(value) == "table" then
            table.insert(inside, name)
        elseif type(value) == "function" then
            table.insert(functions, name)
        end
    end
    table.sort(functions)
    table.sort(inside)
    if #functions > 0 then print(`{path}: {table.concat(functions, " ")}`) end
    for _, name in inside do walk(module[name], `{path}.{name}`) end
end
walk(require("@lute/crypto"), "@lute/crypto")
walk(require("@lute/task"), "@lute/task")
walk(require("@lute/time"), "@lute/time")
walk(require("@neoc/crypto"), "@neoc/crypto")
walk(require("@neoc/task"), "@neoc/task")
walk(require("@neoc/time"), "@neoc/time")
walk(require("@rust/lute").crypto, "@rust/lute/crypto")
walk(require("@rust/std"), "std")
"#;

/// Before you accept a new function, look at what it calls: it must reach nothing outside of the script. Then run this
/// with `ACCEPT=1`.
#[test]
fn a_function_without_a_permission_is_on_the_list() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("main.luau"), SCRIPT).unwrap();
    let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
    neoc.arg("main.luau").current_dir(&dir);
    let output = neoc.env_remove("NEOC_ALLOW").output().unwrap();
    let found = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");

    let list = Path::new(env!("CARGO_MANIFEST_DIR")).join(LIST);
    if env::var_os("ACCEPT").is_some_and(|value| value == "1") {
        fs::write(&list, &found).unwrap();
    }
    let list = fs::read_to_string(&list).unwrap();
    let (mut found, mut listed) = (found.lines(), list.lines());
    loop {
        // One line at a time, because each can be long.
        let lines = (found.next(), listed.next());
        assert_eq!(lines.0, lines.1);
        if lines == (None, None) {
            break;
        }
    }
}
