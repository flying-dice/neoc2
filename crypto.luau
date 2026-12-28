local c = require("@lute/crypto")
local fast = ...
local function show(v)
	if typeof(v) == "buffer" then local s = buffer.tostring(v) return "B" .. #s .. ":" .. (s:gsub(".", function(x) return string.format("%02x", x:byte()) end)) end
	if type(v) == "number" then return string.format("%.17g", v) end
	if type(v)=="string" then return string.format("%q", v) end
	if type(v)=="boolean" or v==nil then return tostring(v) end
	return typeof(v)
end
local hide = false
local function try(name, f, ...)
	local r = table.pack(pcall(function(...) return f(...) end, ...))
	local text
	if r[1] then local parts = {} for i = 2, r.n do parts[#parts+1] = if hide then typeof(r[i]) else show(r[i]) end text = table.concat(parts, " ")
	else text = "ERR " .. (tostring(r[2]):gsub("^[^:]*:(%d+): ", "%1 ")) end
	print(name .. " => " .. text)
end
local b = buffer.fromstring
local key, nonce = b(string.rep("k", 32)), b(string.rep("n", 24))
local wrong = { [1]=1, [2]=1.5, [3]="pears", [4]="", [5]=b("pears"), [6]=b(""), [7]=true, [8]={}, [9]=function() end, [10]=vector.zero, [12]=b("a\0b"), [13]="a\0b", [14]=c.hash.md5, [15]=1e100, [16]=-0, [17]=0/0, [18]=2^53 } :: {any}
for h, f in { md5=1, sha1=1, sha256=1, sha512=1, blake2b256=1 } do end
local hs = { "md5", "sha1", "sha256", "sha512", "blake2b256" }
for _, h in hs do for k = 1, 18 do if k ~= 14 then try(`digest {h} {k}`, c.digest, c.hash[h], wrong[k]) end end end
for k = 1, 18 do if k ~= 14 then try(`digest bad {k}`, c.digest, wrong[k], "x") try(`digest bad2 {k}`, c.digest, wrong[k], nil) end end
try("digest()", c.digest) try("digest(1)", c.digest, c.hash.md5) try("digest(3)", c.digest, c.hash.md5, "x", 1) try("digest nil", c.digest, nil, nil)
hide = true
try("keygen", c.secretbox.keygen) try("keygen(nil)", c.secretbox.keygen, nil) try("keygen(1,2)", c.secretbox.keygen, 1, 2)
local s = c.secretbox
for k = 1, 18 do if k ~= 14 then
	try(`seal {k}`, s.seal, wrong[k]) try(`seal {k} key`, s.seal, wrong[k], key) try(`seal key={k}`, s.seal, "x", wrong[k]) try(`seal both {k}`, s.seal, wrong[k], wrong[k])
end end
try("seal()", s.seal) try("seal(3)", s.seal, "x", key, 1) try("seal 31", s.seal, "x", b(string.rep("k", 31)))
hide = false
local function roundtrip(m) local box = s.seal(m, key) print("box", buffer.len(box.ciphertext), buffer.len(box.nonce), box.key == key, table.isfrozen(box)) try("open", s.open, box) local own = s.seal(m) print(buffer.len(own.key)) try("open own", s.open, own) end
roundtrip("pears") roundtrip("") roundtrip(b("a\0b")) roundtrip(12)
local box = s.seal("pears", key)
local parts = { [1]=nil, [2]=1, [3]="x", [4]=b(""), [5]=b("short"), [6]=b(string.rep("z", 24)), [7]=b(string.rep("z", 32)), [8]=b(string.rep("z", 16)), [9]=true } :: {any}
for i = 1, 9 do for j = 1, 9 do for k = 1, 9 do
	if not (i == 4 or i == 5) or not (j == 6 and k == 7) then try(`open {i} {j} {k}`, s.open, { ciphertext = parts[i], nonce = parts[j], key = parts[k] }) end
end end end
for i = 1, 9 do try(`open c{i}`, s.open, { ciphertext = if i == 4 or i == 5 then parts[1] else parts[i], nonce = box.nonce, key = key }) try(`open n{i}`, s.open, { ciphertext = box.ciphertext, nonce = parts[i], key = key }) try(`open k{i}`, s.open, { ciphertext = box.ciphertext, nonce = box.nonce, key = parts[i] }) end
try("open()", s.open) try("open(2)", s.open, box, 1)
for k = 1, 18 do if k ~= 14 then try(`open bad {k}`, s.open, wrong[k]) end end
local p = c.password
for k = 1, 18 do if k ~= 14 and type(wrong[k]) ~= "string" and type(wrong[k]) ~= "number" then try(`hash {k}`, p.hash, wrong[k]) end end
try("hash()", p.hash) try("hash(2)", p.hash, "x", 1)
local good = "$argon2id$v=19$m=8,t=1,p=1$cAStl2ExHaL92LUGnotERA$CsiOZO7VchTHwEHsN+ee3quu7YJ49AUpGmQ2USqABgM"
for k = 1, 18 do if k ~= 14 then try(`verify bad {k}`, p.verify, wrong[k], "x") try(`verify pw {k}`, p.verify, b(good .. string.rep("\0", 128 - #good)), wrong[k]) end end
try("verify()", p.verify) try("verify(1)", p.verify, b(good)) try("verify(3)", p.verify, b(good), "x", 1)
local function v(name, text) try("verify " .. name .. " " .. text, p.verify, b(text .. string.rep("\0", math.max(1, 128 - #text))), "pears") end
v("good", good)
local salt, h = "cAStl2ExHaL92LUGnotERA", "CsiOZO7VchTHwEHsN+ee3quu7YJ49AUpGmQ2USqABgM"
for _, costs in { "m=8,t=1,p=1", "m=8,t=1", "m=8,p=1", "t=1,p=1", "t=1,m=8,p=1", "m=8,t=1,p=1,", "m=8,t=1,p=1,x=1", "m=08,t=1,p=1", "m=+8,t=1,p=1", "m=8,t=1,p=2", "m=7,t=1,p=1", "m=8,t=0,p=1", "m=8,t=1,p=0", "m=0,t=1,p=1", "m=8,t=01,p=1", " m=8,t=1,p=1", "m=8,t=1,p=1,keyid=Zm9v", "m=8,t=1,p=1,data=Zm9v", "m=8;t=1;p=1", "m=8,t=1,p=1 ", "", "m=4294967296,t=1,p=1", "m=99999999999999999999,t=1,p=1", "m=8,t=4294967296,p=1", "m=8,t=1,p=16777216", "m=8,t=1,p=4294967295", "M=8,t=1,p=1", "m=8,m=8,t=1,p=1", "m=16,t=2,p=1", "m=1048577,t=1", "m=1048577,p=1", "m=1048576,t=99,p=0" } do
	v("costs", `$argon2id$v=19${costs}${salt}${h}`)
end
for _, version in { "$v=19", "", "$v=16", "$v=20", "$v=019", "$v=", "$v=x", "$V=19", "$v=4294967315" } do v("version", `$argon2id{version}$m=8,t=1,p=1${salt}${h}`) end
for _, a in { "argon2i", "argon2d", "argon2", "Argon2id", "argon2idx", "scrypt", "" } do v("algo", `${a}$v=19$m=8,t=1,p=1${salt}${h}`) end
for _, x in { "", "c", "cA", "cAS", "cASt", "cAStl2ExHaI", "cAStl2ExHaL", "cAStl2ExHaL9", "cAStl2ExHaL92LUGnotERB", "cAStl2ExHaL92LUGnotERA==", "cAStl2ExHaL92LUGnot!RA", "cAStl2ExHaL92LUGnotE-A" , string.rep("cASt", 10), string.rep("cASt", 16), string.rep("cASt", 17)} do v("salt", `$argon2id$v=19$m=8,t=1,p=1${x}${h}`) end
for _, x in { "", "C", "Cs", "CsiO", "CsiOZO7VchTHwEHsN+ee3g", h .. "=", h .. "$", h .. "$x", h .. " ", h:sub(1, 42), h:sub(1, 40), h .. "A", "CsiOZO7VchTHwEHsN+ee3quu7YJ49AUpGmQ2USqABgN", h .. h, string.rep("CsiO", 23) } do v("hash", `$argon2id$v=19$m=8,t=1,p=1${salt}${x}`) end
for _, x in { "", "$", "x", " " .. good, good:sub(2), "$" .. good, "pears" } do v("whole", x) end
-- of the length of the buffer
for _, n in { 0, 1, 10, 97, 98, 99, 127, 128, 129, 200 } do local buf = buffer.create(n) buffer.writestring(buf, 0, good:sub(1, n)) if n >= 128 or n > #good then try("verify size " .. n, p.verify, buf, "pears") end end
for _, w in { "2i-ok" } do v(w, "$argon2i$v=19$m=8,t=3,p=1$c2FsdHNhbHQxMjM0$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA") end
print(typeof(c.hash.md5), type(c.hash.md5), c.hash.md5 == c.hash.md5, c.hash.md5 == c.hash.sha1)
for _, t in { c, c.hash, c.secretbox, c.password } :: {any} do local ks = {} for k, x in t do ks[#ks+1] = k .. ":" .. type(x) end table.sort(ks) print(table.isfrozen(t), table.concat(ks, " ")) end
