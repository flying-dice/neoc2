--!strict
-- `@lute/system`.
local system = require("@rust/lute").system

local BYTES_PER_MEBIBYTE = 2 ^ 20
-- `system.processors` gives them in this order: model, speed, user, nice, system, idle and irq.
local TEXTS_PER_PROCESSOR = 7

export type CpuInfo = {
	model: string,
	speed: number,
	times: { sys: number, idle: number, irq: number, nice: number, user: number },
}

return table.freeze({
	os = system.operating_system(),
	arch = system.architecture(),
	threadCount = system.thread_count,
	tmpdir = system.temporary_directory,
	hostName = system.host_name,
	uptime = system.uptime,
	-- In units of 2^20 bytes. Lute's documentation says bytes, but its code gives these.
	totalMemory = function(): number
		local total = system.memory()
		return total / BYTES_PER_MEBIBYTE
	end,
	-- What programs can still get, also where the system now keeps parts of files.
	freeMemory = function(): number
		local _, available = system.memory()
		return available / BYTES_PER_MEBIBYTE
	end,
	-- Only on Linux. On any other system it is an error, because there Rust needs unsafe code for this.
	cpus = function(): { CpuInfo }
		local cpus = {}
		local texts = system.processors()
		for place = 1, #texts, TEXTS_PER_PROCESSOR do
			local model, speed, user, nice, sys, idle, irq = table.unpack(texts, place, place + TEXTS_PER_PROCESSOR - 1)
			table.insert(cpus, {
				model = model,
				speed = tonumber(speed) or 0,
				times = {
					user = tonumber(user) or 0,
					nice = tonumber(nice) or 0,
					sys = tonumber(sys) or 0,
					idle = tonumber(idle) or 0,
					irq = tonumber(irq) or 0,
				},
			})
		end
		return cpus
	end,
})
