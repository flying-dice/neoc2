local task=require("@lute/task")
local outer=coroutine.running()
local c=coroutine.create(function() print("in", task.defer(outer, "z")) print(coroutine.status(outer)) print(pcall(task.spawn,outer)) end)
print("res", coroutine.resume(c)) print("res2", select("#", task.spawn(c))) print("y", coroutine.yield())
