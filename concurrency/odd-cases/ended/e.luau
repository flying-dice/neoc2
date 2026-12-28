local task=require("@lute/task")
local function work() print('ran') task.wait() print('end') end
print(coroutine.resume(task.delay(0.05, work)))
print(coroutine.resume(task.defer(work)))
local asks = task.defer(function() coroutine.yield() print('asks') end)
coroutine.resume(asks)
coroutine.resume(task.delay(0.05, print, 'x'), 'ended')
