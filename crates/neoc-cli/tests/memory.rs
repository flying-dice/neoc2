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
    local fits, text = pcall(string.rep, "x", 10_000_000 + #texts)
    if not fits then break end
    table.insert(texts, text)
end
"#;

#[test]
fn a_result_that_cannot_be_copied_is_an_error_in_the_script() {
    assert_eq!(
        printed_with_full_memory("print(pcall(std.primitive.str.strip_prefix, texts[1], ''))"),
        "false\tnot enough memory\n"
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

/// Each fills one until no more fits, and then goes on with the next.
const FILL_CONTAINERS: &str = r#"
local std = require("@rust/std")
local of = std.collections
local function fill(container, add)
    local fits, problem = pcall(function()
        for number = 1, math.huge do add(container, number) end
    end)
    print(fits, (string.gsub(problem, "^.*: ", "")), container:len() > 1000)
    container:clear()
end
fill(std.vec.Vec.new(), function(list, number) list:push(number) end)
fill(of.VecDeque.new(), function(list, number) list:push_back(number) end)
fill(of.BinaryHeap.new(), function(heap, number) heap:push(number) end)
fill(of.LinkedList.new(), function(list, number) list:push_back(number) end)
fill(of.HashMap.new(), function(map, number) map:insert(number, number) end)
fill(of.HashSet.new(), function(set, number) set:insert(number) end)
fill(of.BTreeMap.new(), function(map, number) map:insert(number, number) end)
fill(of.BTreeSet.new(), function(set, number) set:insert(number) end)
"#;

#[test]
fn a_container_that_cannot_grow_is_an_error_in_the_script() {
    assert_eq!(
        printed_with(300_000, FILL_CONTAINERS),
        "false\tnot enough memory\ttrue\n".repeat(8)
    );
}

#[test]
fn a_container_that_cannot_take_all_of_another_is_an_error_in_the_script() {
    let script = r#"
local std = require("@rust/std")
local one, other = std.collections.BTreeMap.new(), std.collections.BTreeMap.new()
while pcall(one.insert, one, one:len(), 0) and pcall(other.insert, other, other:len(), 0) do end
print(pcall(one.append, one, other))
print(one:len() > 1000, other:len() > 1000)
"#;
    assert_eq!(
        printed_with(300_000, script),
        "false\tappend: not enough memory\ntrue\ttrue\n"
    );
}

/// Rust adds the shorter heap to the longer one, so it is the longer one that has to grow.
#[test]
fn a_heap_that_cannot_take_all_of_a_longer_one_is_an_error_in_the_script() {
    let script = r#"
local std = require("@rust/std")
local one, other = std.collections.BinaryHeap.new(), std.collections.BinaryHeap.new()
one:push(1)
for number = 1, 2 ^ 21 do other:push(number) end
print(pcall(one.append, one, other))
print(one:len(), other:len())
"#;
    // The longer one is full with 64 MB, and grows to 128 MB.
    assert_eq!(
        printed_with(150_000, script),
        "false\tappend: not enough memory\n1\t2097152\n"
    );
}

/// What takes values out or gives memory back needs none, so a script can go on with it.
#[test]
fn a_script_without_memory_can_free_some() {
    let script = r#"
local list, map, table = std.vec.Vec.new(), std.collections.BTreeMap.new(), std.collections.HashMap.new()
while pcall(map.insert, map, map:len(), 0) do end
print(pcall(map.first_key_value, map))
print(pcall(map.pop_first, map))
map:clear()
while pcall(list.push, list, 0) do end
list:clear()
print(pcall(list.shrink_to_fit, list), list:capacity())
while pcall(table.insert, table, table:len(), 0) do end
table:clear()
print(pcall(table.shrink_to_fit, table), table:capacity())
"#;
    assert_eq!(
        printed_with_full_memory(script),
        "true\t0\t0\ntrue\t0\t0\ntrue\t0\ntrue\t0\n"
    );
}

/// Rust needs memory of its own for each of these, for which nobody can ask the value.
#[test]
fn small_values_that_do_not_fit_are_an_error_in_the_script() {
    let makes = [
        "std.rc.Rc.new(1)",
        "std.sync.Arc.new(1)",
        "std.boxed.Box.new(1)",
        "(std.sync.mpsc.channel())",
        "sender:send(1)",
    ];
    for make in makes {
        let script = format!(
            r#"
local std = require("@rust/std")
local sender, receiver = std.sync.mpsc.channel()
local kept = table.create(2000000)
local fits, problem = pcall(function()
    while true do table.insert(kept, {make} or false) end
end)
local count = #kept
kept = nil
print(fits, string.find(problem, "not enough memory") ~= nil, count > 1000, (pcall(receiver.try_recv, receiver)))
"#
        );
        let sent = make.contains("send");
        // Which of Luau and Rust is the first without memory depends on how much there is.
        for memory in [180_000, 200_000, 220_000] {
            let printed = printed_with(memory, &script);
            assert_eq!(printed, format!("false\ttrue\ttrue\t{sent}\n"), "{make}");
        }
    }
}

#[test]
fn a_loop_that_does_not_fit_is_an_error_in_the_script() {
    let script = r#"
local std = require("@rust/std")
local list = std.vec.Vec.new()
list:push(1)
local start = getmetatable(list).__iter
local kept = table.create(2000000)
local fits, problem = pcall(function()
    while true do table.insert(kept, start(list)) end
end)
local count = #kept
kept = nil
print(fits, string.find(problem, "not enough memory") ~= nil, count > 1000)
"#;
    for memory in [180_000, 200_000, 220_000] {
        assert_eq!(printed_with(memory, script), "false\ttrue\ttrue\n");
    }
}

/// Each loop has to know which function ended it.
#[test]
fn to_end_many_loops_needs_no_memory_for_each() {
    let script = r#"
local std = require("@rust/std")
local list = std.vec.Vec.new()
list:push(1)
local start = getmetatable(list).__iter
local kept = table.create(2000000)
local reserve = std.collections.BTreeMap.new()
for key = 1, 5000 do reserve:insert(key, key) end
pcall(function()
    while true do table.insert(kept, start(list)) end
end)
reserve:clear()
local fits, problem = pcall(list.clear, list)
local step = kept[#kept]
kept = nil
print(fits or problem, string.find(select(2, pcall(step)), "'clear' ended this loop") ~= nil)
"#;
    for memory in [180_000, 200_000, 220_000] {
        assert_eq!(printed_with(memory, script), "true\ttrue\n");
    }
}

fn printed_with_full_memory(script: &str) -> String {
    printed_with(200_000, &format!("{FILL_MEMORY}{script}"))
}

/// The memory is in kilobytes.
fn printed_with(memory: u32, script: &str) -> String {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("main.luau"), script).unwrap();
    let command = format!(r#"ulimit -v {memory} && exec "$0" -A main.luau"#);
    let output = Command::new("sh")
        .args(["-c", &command])
        .arg(env!("CARGO_BIN_EXE_neoc"))
        .env_remove("NEOC_ALLOW")
        .current_dir(&dir)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{}: {stderr}", output.status);
    String::from_utf8(output.stdout).unwrap()
}
