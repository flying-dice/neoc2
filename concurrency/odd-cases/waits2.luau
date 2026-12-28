local task=require("@lute/task")
local c=coroutine.create(function() print("w", task.wait(0.05)) end)
coroutine.resume(c) task.spawn(c,"s") print(coroutine.status(c)) task.wait(0.1) print(coroutine.status(c)) print(coroutine.resume(c)) print(coroutine.status(c))
