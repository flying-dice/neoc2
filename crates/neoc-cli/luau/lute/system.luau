--!strict
--!optimize 1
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

local host_name = with_text_errors(system.host_name, 2)
local processors = with_text_errors(system.processors, 2)
local temporary_directory = with_text_errors(system.temporary_directory, 2)
local uptime = with_text_errors(system.uptime, 2)

-- Each function has the name that Lute gives it, which a stack trace shows.
local library = {
	os = system.operating_system(),
	arch = system.architecture(),
}

function library.threadCount(): number
	return system.thread_count()
end

function library.tmpdir(): string
	return temporary_directory()
end

function library.hostName(): string
	return host_name()
end

function library.uptime(): number
	return uptime()
end

-- In units of 2^20 bytes. Lute's documentation says bytes, but its code gives these.
function library.totalMemory(): number
	return system.total_memory() / BYTES_PER_MEBIBYTE
end

function library.freeMemory(): number
	return system.free_memory() / BYTES_PER_MEBIBYTE
end

-- Only on Linux. Elsewhere it is an error.
function library.cpus(): { CpuInfo }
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
end

return table.freeze(library)
