-- Runs one of Lute's own test files, as `lute test` does. `features.rs` puts its name in
-- place of FILE, and writes the `.config.luau` that says where `@tests` is.
local luau = require("@std/luau")
local process = require("@std/process")
local test = require("@std/test")
local reporter = require("@std/test/reporter")
local runner = require("@std/test/runner")

luau.loadModule("tests/FILE.luau")

local result = runner.run(test._registered())
reporter.simple(result)
process.exit(if result.failed == 0 and result.total > 0 then 0 else 1)
