-- What a script gets first of all that has finished while it was busy.
local fs = require("@lute/fs")
local process = require("@lute/process")
local task = require("@lute/task")
local vm = require("@lute/vm")

local function be_busy(seconds: number)
	local start = os.clock()
	while os.clock() - start < seconds do
	end
end

-- Long enough for all that takes no time, also on a slow computer.
local LONG = 0.6

local function show(name: string, wait: () -> ())
	task.spawn(function()
		wait()
		print(name)
	end)
end

local function sleep(seconds: number)
	return function()
		process.run({ "sleep", tostring(seconds) })
	end
end

local function look()
	fs.type("order.luau")
end

print("# a time, a program and a file")
task.delay(0, print, "time")
show("program", sleep(0))
show("file", look)
be_busy(LONG)
task.wait(0.1)
print("waited")

print("# programs that end in another order than they start")
show("first", sleep(0.3))
show("second", sleep(0.15))
show("third", sleep(0))
be_busy(LONG)
show("file", look)
task.delay(0, print, "time")
be_busy(LONG)
task.wait(0.1)

print("# another VM")
local other = vm.create("./order-vm")
other.answer()
task.delay(0, print, "time")
show("file", look)
be_busy(LONG)
show("vm", other.answer)
be_busy(LONG)
task.wait(0.1)

print("# reading takes one turn more")
local file = fs.open("order.luau")
show("read", function()
	fs.read(file)
end)
show("file", look)
task.delay(0, print, "time")
be_busy(LONG)
task.wait(0.1)

print("# a program whose coroutine is closed holds up nobody")
local closed = task.spawn(sleep(0))
show("program", sleep(0))
task.delay(0, print, "time")
be_busy(LONG)
coroutine.close(closed)
task.wait(0.1)

print("# a change in a folder")
fs.mkdir("order-watched")
local watcher = fs.watch("order-watched", function(name)
	print("change", name)
	task.defer(print, "later", name)
end)
-- Directly after a file, the order of a change and a file is up to Linux.
task.wait(0.01)
task.spawn(process.run, { "mkdir", "order-watched/a" })
be_busy(LONG)
task.delay(0, print, "time")
show("file", look)
be_busy(LONG)
task.wait(0.1)

print("# a watcher that is closed after a change still tells of it")
task.spawn(process.run, { "mkdir", "order-watched/b" })
be_busy(LONG)
task.defer(function()
	watcher:close()
	print("closed")
end)
task.wait(0.1)

print("# it also tells of what has changed before the turn that closes it, and of nothing after that")
watcher = fs.watch("order-watched", function(name)
	print("change", name)
	if name == "c" then
		task.spawn(process.run, { "mkdir", "order-watched/e" })
		be_busy(LONG)
		watcher:close()
	end
end)
task.spawn(process.run, { "mkdir", "order-watched/c" })
be_busy(LONG)
task.defer(function()
	task.spawn(process.run, { "mkdir", "order-watched/d" })
	be_busy(LONG)
end)
task.wait(0.1)
task.wait(0.1)

print("# so does one that replaces the last one")
watcher = fs.watch("order-watched", print)
task.wait(0.01)
watcher:close()
task.defer(function()
	watcher = fs.watch("order-watched", function(name)
		print("change", name)
	end)
	task.spawn(process.run, { "mkdir", "order-watched/f" })
	be_busy(LONG)
end)
task.defer(function()
	watcher:close()
	print("closed")
end)
task.wait(0.1)
for _, name in { "a", "b", "c", "d", "e", "f" } do
	fs.rmdir(`order-watched/{name}`)
end
fs.rmdir("order-watched")
