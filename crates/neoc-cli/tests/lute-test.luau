-- Runs one of Lute's own test files, as `lute test` does. `features.rs` puts its name in
-- place of FILE, and writes the `.config.luau` that says where `@tests` is.
local process = require("@std/process")
local test = require("@std/test")
local reporter = require("@std/test/reporter")
local runner = require("@std/test/runner")

-- A test file has no result, which is an error once all of it has run. The error says what is loaded here, so it is
-- not about another file that the test file loads.
local _, problem = pcall(require, "@tests/FILE")
assert(string.find(tostring(problem), "module @tests/FILE must return a single value", 1, true), problem)

local result = runner.run(test._registered())
reporter.simple(result)
process.exit(if result.failed == 0 and result.total > 0 then 0 else 1)
