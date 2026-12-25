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
		local function number(place: number): number
			return tonumber(texts[place]) or 0
		end
		for place = 1, #texts, TEXTS_PER_PROCESSOR do
			table.insert(cpus, {
				model = texts[place],
				speed = number(place + 1),
				times = {
					user = number(place + 2),
					nice = number(place + 3),
					sys = number(place + 4),
					idle = number(place + 5),
					irq = number(place + 6),
				},
			})
		end
		return cpus
	end,
})
