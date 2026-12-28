local v=require("@lute/vm").create("./m") for i=1,20 do v.f() end error("x")
