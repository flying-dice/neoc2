local t=require("@lute/time")
local d=t.duration.seconds(1)
local i=t.now()
for _,v in {d,i} do
 print(type(v),typeof(v),getmetatable(v),pcall(function() return #v end))
 print(pcall(function() return v.x end)) print(pcall(function() v.x=1 end)) print(pcall(function() return v() end))
 print(pcall(function() return v..'a' end)) print(pcall(function() return -v end)) print(pcall(setmetatable,v,{}))
 print(pcall(function() for _ in v do end end)) print(pcall(rawget,v,"x")) print(pcall(rawequal,v,v)) print(pcall(next,v)) print(pcall(table.clone,v)) print(pcall(function() return v<1 end))
 print(pcall(function() return v==1, v==newproxy() end))
end
