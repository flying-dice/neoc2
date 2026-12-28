local t=require("@lute/time")
local D=t.duration
local n=0
local function p(...) n+=1 print(n,...) end
local function all(d)
 p(tostring(d),d:toNanoseconds(),d:toMicroseconds(),d:toMilliseconds(),d:toSeconds(),d:toMinutes(),d:toHours(),d:toDays(),d:toWeeks(),d:subsecnanos(),d:subsecmicros(),d:subsecmillis())
end
for _,x in {0,-0.0,0.5,1,999,999999,999999.5,999999.9999,1000000,1000000.1,1000001,1999999,2000000,2e6+0.5,1e9} do all(D.microseconds(x)) end
local m=D.microseconds(1e6)
all(m+m) all(m+m+m) all(m-D.nanoseconds(1)) all(D.nanoseconds(1)-m) all(m*2) all(m/3) all(m+D.nanoseconds(999999999))
p(m==D.seconds(1), m<D.seconds(1), m<=D.seconds(1), D.seconds(1)<m, m>D.nanoseconds(5))
all(D.seconds(1)/-0) all(D.seconds(1)*-1)
-- negative ones, from instants
local a=t.now() local s=os.clock() while os.clock()-s<0.002 do end local b=t.now()
local neg,pos=a-b,b-a
p(neg:subsecnanos()<0,neg:toSeconds()<0,neg:toSeconds()==-pos:toSeconds(),neg:subsecnanos()==-pos:subsecnanos(),neg:subsecmillis()<=-1,neg:toDays(),neg:toWeeks(),neg<pos,neg==pos,neg<D.nanoseconds(0))
p((string.gsub(tostring(neg),"%d%d%d%d%d%d$","")))
p((string.gsub(tostring(neg*0.1),"%d%d%d%d%d%d%d$","")), tostring(neg*0), tostring(neg*-1), tostring(neg*0.25):sub(1,13))
all(neg+pos) p(tostring(neg-neg), tostring(pos-pos)) p((neg-pos):toSeconds()>0.9)
all(a-a)
p(pcall(function() return a+b end)) p(a==a,a<b,b<a,a<=b,a==b)
for _,v in {D.seconds(1),a} do for _,f in {table.clone,table.freeze,getmetatable,rawlen,next,ipairs} do p(pcall(f,v)) end end
for _,bad in {newproxy(),{},setmetatable({},{__type="duration"}),"x",a} do
 for _,f in {t.since,D.seconds(1).toSeconds,a.elapsed,function(x) return D.seconds(1)+x end,function(x) return a-x end,function(x) return x<a end,function(x) return D.seconds(1)==x end} do p(pcall(function() local r=f(bad) return type(r) end)) end
end
local c=require("@lute/crypto")
local function o(box) p(pcall(c.secretbox.open,box)) end
local function lazy(over) return setmetatable({},{__index=function(_,k) print("read",k) local v=over[k] if type(v)=="function" then return v() end return v end}) end
local bad=function() error("boom",0) end
local B=buffer.create
for _,ct in {false,B(0),B(16),"x",bad} do for _,no in {false,B(1),B(24),bad} do for _,k in {false,B(1),B(32),1,bad} do o(lazy{ciphertext=ct,nonce=no,key=k}) end end end
o(5) o("abc") o(nil) o(newproxy())
local task=require("@lute/task")
p(pcall(task.wait,newproxy())) p(pcall(task.wait,a)) p(pcall(task.delay,a,print)) p(pcall(task.delay,{},print)) p(type(task.wait(D.milliseconds(5)))) p(pcall(task.wait,{}) )
print(a==a, #tostring(a)>5)
