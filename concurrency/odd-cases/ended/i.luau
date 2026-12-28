local task=require("@lute/task")
for case=1,2 do
for _,schedule in {task.defer, function(...) return task.delay(0.01, ...) end} do
local ended = coroutine.create(function() end)
if case==1 then coroutine.resume(ended) else coroutine.close(ended) end
schedule(ended) task.wait(0.02) print("nothing") schedule(ended,1,2) schedule(ended) task.wait(0.02) print(coroutine.status(ended))
end end
