local c=require("@lute/crypto").hash
local m,s=c.md5,c.sha1
local function t(n,f) print(n, pcall(f)) end
t("neg",function() return -m end) t("lt",function() return m<s end) t("le",function() return m<=s end) t("lt1",function() return m<1 end)
t("add",function() return m+m end) t("add1",function() return m+1 end) t("1idiv",function() return 1//m end) t("mod",function() return "a"%m end)
t("concat",function() return m.."a" end) t("concat",function() return "a"..m end) t("concat",function() return m..s end) t("eq",function() return m==c.md5, m==s end)
t("idx",function() return m.x end) t("idx",function() return m["max"] end) t("set",function() m.x=1 end) t("len",function() return #m end) t("call",function() return m() end) t("pow",function() return m^2 end)
t("mt",function() return getmetatable(m) end) t("type",function() return type(m),typeof(m) end) t("str",function() return (tostring(m):gsub("0x%x+","P")) end)
t("setmt",function() return setmetatable(m,{}) end) t("iter",function() for a in m do end end) t("key",function() return ({[m]=1})[c.md5] end)
t("fmt",function() return (string.format("%s",m):gsub("0x%x+","P")) end)t("fmt",function() return (string.format("%*",m):gsub("0x%x+","P")) end)
t("itp",function() return ((`{m}`):gsub("0x%x+","P")) end)
