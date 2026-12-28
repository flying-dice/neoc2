local task=require("@lute/task")
print(pcall(task.deferSelf, 1)) print("d", task.deferSelf())
local c=coroutine.create(function() print("s", task.deferSelf()) print("t", coroutine.yield()) end) coroutine.resume(c) coroutine.resume(c, "early") task.wait(0.01) print(coroutine.status(c))
