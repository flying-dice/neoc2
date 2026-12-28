local t=require("@lute/time")
local a=t.now()
for i=1,2000 do local b=t.now() local d,e=(b-a):toSeconds(),(a-b):toSeconds()
 local f=buffer.create(4) buffer.writef32(f,0,d) assert(math.abs(buffer.readf32(f,0)-d)<2e-9 and d==-e)
 local s=t.since(b) buffer.writef32(f,0,s) assert(buffer.readf32(f,0)==s) s=b:elapsed() buffer.writef32(f,0,s) assert(buffer.readf32(f,0)==s) end
print("ok")
