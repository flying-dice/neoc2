--!strict
--!optimize 1
-- `@lute/system`. Lute's `cpus`, `freeMemory`, `hostName`, `totalMemory` and `uptime` are not built yet.
local system = require("@rust/lute").system
local with_text_errors = require("@internal/errors").with_text_errors

return table.freeze({
	os = system.operating_system(),
	arch = system.architecture(),
	threadCount = system.thread_count,
	tmpdir = with_text_errors(system.temporary_directory, 1),
})
