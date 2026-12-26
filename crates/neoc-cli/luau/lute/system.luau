--!strict
-- `@lute/system`. Lute's `cpus`, `freeMemory`, `hostName`, `totalMemory` and `uptime` are not built yet.
local system = require("@rust/lute").system
local with_texts = require("@internal/errors").with_texts

return table.freeze({
	os = system.operating_system(),
	arch = system.architecture(),
	threadCount = system.thread_count,
	tmpdir = with_texts(system.temporary_directory, 1),
})
