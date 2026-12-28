local task=require("@lute/task")
print("ret", task.defer(coroutine.running(), 1, 2)) print("got", coroutine.yield())
print("ret", task.delay(0.01, coroutine.running(), 3, 4)) print("got", coroutine.yield())
