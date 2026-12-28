local task=require("@lute/task")
local c=task.spawn(function() task.wait(0.3) print("no") end) coroutine.close(c) task.delay(0.1,error,"e") 
