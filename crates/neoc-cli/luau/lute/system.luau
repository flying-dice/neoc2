--!strict
-- `@lute/system`.
local system = require("@rust/lute").system

local BYTES_PER_MEBIBYTE = 2 ^ 20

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
	freeMemory = function(): number
		local _, free = system.memory()
		return free / BYTES_PER_MEBIBYTE
	end,
	cpus = function(): { CpuInfo }
		local cpus = {}
		for place = 0, system.processor_count() - 1 do
			local model, speed, user, nice, sys, idle, irq = system.processor(place)
			local times = { sys = sys, idle = idle, irq = irq, nice = nice, user = user }
			table.insert(cpus, { model = model, speed = speed, times = times })
		end
		return cpus
	end,
})
