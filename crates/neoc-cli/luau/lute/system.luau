--!strict
-- `@lute/system`. Lute's `cpus`, `freeMemory`, `hostName`, `totalMemory` and `uptime` are not built yet.
local system = require("@rust/lute/system")

return table.freeze({
	os = system.operating_system(),
	arch = system.architecture(),
	threadCount = system.thread_count,
	tmpdir = system.temporary_directory,
})
