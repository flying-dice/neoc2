local c = require("@lute/crypto")
local function s(v) return (string.gsub(type(v) == "buffer" and "buf " .. buffer.len(v) or type(v) == "table" and "table" or tostring(v), "0x%x+", "PTR")) end
local pool = { { nil }, { "" }, { "abc" }, { 3 }, { buffer.fromstring("abc") }, { {} }, { true }, { buffer.create(32) }, { string.rep("k", 32) }, { print }, { c.hash.md5 } }
local function each(name, f) for i = 1, 11 do for j = 1, 11 do for k = 1, 11, 2 do
	local r = table.pack(pcall(f, pool[i][1], pool[j][1], pool[k][1])) local o = {} for n = 1, r.n do o[n] = s(r[n]) end print(name, i, j, k, table.concat(o, " ")) end end end end
each("digest", c.digest) each("seal", c.secretbox.seal) each("open", c.secretbox.open) each("keygen", c.secretbox.keygen) each("verify", c.password.verify)
for i = 1, 11 do local r = table.pack(pcall(c.password.hash, pool[i][1])) print("hash", i, s(r[1]), s(r[2])) end
