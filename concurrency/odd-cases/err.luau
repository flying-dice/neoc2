local task=require("@lute/task")
local c=coroutine.create(function() print(pcall(task.wait, 0.01)) error("boom",0) end) coroutine.resume(c) task.wait(0.05) print(coroutine.status(c)) task.defer(c) print(coroutine.resume(c))
task.delay(0.05, print, "later") error("main",0)
