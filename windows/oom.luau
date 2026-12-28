local crypto=require("@lute/crypto")
print(pcall(crypto.password.hash,"pears"))
local b=buffer.fromstring("$argon2id$v=19$m=1048576,t=1,p=1$cAStl2ExHaL92LUGnotERA$CsiOZO7VchTHwEHsN+ee3quu7YJ49AUpGmQ2USqABgM"..string.rep("\0",9))
print(pcall(crypto.password.verify,b,"pears"))
