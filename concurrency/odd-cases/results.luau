local task=require("@lute/task")
local c=task.spawn(function() return 1,2 end) print(coroutine.status(c)) print(coroutine.resume(c)) print(coroutine.status(c))
local c=coroutine.create(function() return 1,2 end) task.defer(c) task.wait(0.01) print(coroutine.status(c)) print(coroutine.resume(c)) 
