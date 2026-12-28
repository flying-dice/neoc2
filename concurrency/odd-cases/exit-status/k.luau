local task=require("@lute/task") local v=require("@lute/vm").create("./m") task.wait(0.01) v.f() error("x")
