--!strict
-- `@lute/system`.
local system = require("@rust/lute").system
local with_text_errors = require("@internal/errors").with_text_errors

local BYTES_PER_MEBIBYTE = 2 ^ 20
-- `system.processors` gives them in this order: model, speed, user, nice, system, idle and irq.
local TEXTS_PER_PROCESSOR = 7

export type CpuInfo = {
	model: string,
	speed: number,
	times: { sys: number, idle: number, irq: number, nice: number, user: number },
}

local processors = with_text_errors(system.processors, 2)

return table.freeze({
	os = system.operating_system(),
	arch = system.architecture(),
	threadCount = system.thread_count,
	tmpdir = with_text_errors(system.temporary_directory, 1),
	hostName = with_text_errors(system.host_name, 1),
	uptime = with_text_errors(system.uptime, 1),
	-- In units of 2^20 bytes. Lute's documentation says bytes, but its code gives these.
	totalMemory = function(): number
		return system.total_memory() / BYTES_PER_MEBIBYTE
	end,
	freeMemory = function(): number
		return system.free_memory() / BYTES_PER_MEBIBYTE
	end,
	-- Only on Linux. Elsewhere it is an error.
	cpus = function(): { CpuInfo }
		local cpus = {}
		local texts = processors()
		for place = 1, #texts, TEXTS_PER_PROCESSOR do
			local model, speed, user, nice, sys, idle, irq = table.unpack(texts, place, place + TEXTS_PER_PROCESSOR - 1)
			local function number(text: string): number
				return tonumber(text) :: number
			end
			table.insert(cpus, {
				model = model,
				speed = number(speed),
				times = { user = number(user), nice = number(nice), sys = number(sys), idle = number(idle), irq = number(irq) },
			})
		end
		return cpus
	end,
})
