local task=require("@lute/task")
local c=coroutine.create(function() print("w", task.wait(0.05)) print("w2", task.wait(0.08)) print("w3", coroutine.yield()) end)
coroutine.resume(c) task.resume(c,"s") task.wait(0.1) print(coroutine.status(c)) task.wait(0.2) print(coroutine.status(c))
