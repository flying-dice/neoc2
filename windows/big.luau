local crypto=require("@lute/crypto")
local function v(b) print(pcall(crypto.password.verify,b,"pears")) end
local n=2^29
local b=buffer.create(n) buffer.fill(b,0,36,n-1) v(b)
local pre="$argon2id$v=19$m=8,t=1,p=1$"
buffer.fill(b,0,65,n-1) buffer.writestring(b,0,pre) v(b)
buffer.writestring(b,0,pre.."AAAAAAAAAAAAAAAA$") v(b)
