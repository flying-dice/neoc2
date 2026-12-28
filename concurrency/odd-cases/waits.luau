local task=require("@lute/task")
local c=coroutine.create(function() print("w", task.wait(0.05)) print("y", coroutine.yield()) print("y2", coroutine.yield()) end)
print(coroutine.resume(c)) print(coroutine.status(c)) print(coroutine.resume(c, "early", 2)) print(coroutine.status(c)) task.wait(0.1) print(coroutine.status(c))
