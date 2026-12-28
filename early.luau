local process, io, task = require("@lute/process"), require("@lute/io"), require("@lute/task")
local function show(...)
	local out = {}
	for i = 1, select("#", ...) do
		local v = select(i, ...)
		out[i] = if type(v) == "table" then `\{{v.ok} {v.exitcode} {v.signal} {v.stdout}|{v.stderr}\}` else tostring(v)
	end
	print(table.concat(out, ","))
end
local c = coroutine.create(function()
	show("a", process.run({ "/bin/sh", "-c", "echo hi" }))
	show("b", coroutine.yield())
	show("c", process.system("exit 3", { system = "/bin/sh" }))
	show("d", pcall(coroutine.yield))
	show("e", process.run({ "/bin/sh", "-c", "kill -9 $$" }))
	show("f", process.run({ "/bin/sh", "-c", "(sleep 0.05; echo later) & echo now" }))
end)
show(coroutine.resume(c))
show(coroutine.resume(c, "x", 2))
task.wait(0.3)
show(coroutine.resume(c, "y"))
task.wait(0.8)
local h = process.homedir()
process.env.HOME = nil
show(h, process.homedir())
process.env.HOME = "/x"
show(process.homedir())
process.env.HOME = ""
show("[" .. process.homedir() .. "]")
