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
