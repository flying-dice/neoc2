local task=require("@lute/task")
print(pcall(task.spawn, coroutine.running(), 1)) print(pcall(task.resume, coroutine.running()))
local c=coroutine.create(print) print(task.resume(c, 1, 2)==c, coroutine.status(c)) print(pcall(task.resume, c, 3)) print(pcall(task.spawn, c))
print(select("#", task.spawn(print, 1)), task.spawn(error,"x")~=nil) print(pcall(task.delay, 0.01, print, 5)) task.wait(0.05)
