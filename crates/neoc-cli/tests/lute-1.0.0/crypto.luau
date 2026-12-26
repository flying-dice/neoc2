-- Prints what `@lute/crypto` gives, a line for each expression. `crypto-expected.txt` is what Lute 1.0.0 printed, `crypto-differences.txt` where
-- neoc differs, and `lute_reference.rs` compares. No line depends on random bytes. To make `crypto-expected.txt` again, with Lute 1.0.0 for
-- Linux on x86-64:
--   lute crypto.luau >crypto-expected.txt
local crypto = require("@lute/crypto")
local task = require("@lute/task")
local time = require("@lute/time")

-- Without their types, because the wrong arguments here are meant.
local digest, password, secretbox = crypto.digest :: any, crypto.password :: any, crypto.secretbox :: any
local hash: any = crypto.hash

local function hex(bytes: buffer): string
	local digits = {}
	for place = 0, buffer.len(bytes) - 1 do
		table.insert(digits, string.format("%02x", buffer.readu8(bytes, place)))
	end
	return table.concat(digits)
end

local function from_hex(digits: string): buffer
	local bytes = buffer.create(#digits // 2)
	for place = 0, buffer.len(bytes) - 1 do
		buffer.writeu8(bytes, place, tonumber(string.sub(digits, place * 2 + 1, place * 2 + 2), 16) :: number)
	end
	return bytes
end

local function shown(value: any): string
	if type(value) == "buffer" then
		return `{buffer.len(value)} bytes {hex(value)}`
	elseif type(value) == "table" or type(value) == "userdata" then
		return typeof(value)
	end
	return tostring(value)
end

local function show(expression: string, f: (...any) -> ...any, ...: any)
	local results = table.pack(pcall(f, ...))
	local texts = {}
	for index = 2, results.n do
		-- An error of Rust is a table that gives its text.
		local text = if results[1] then shown(results[index]) else tostring(results[index])
		-- Lute says "./crypto.luau" for the script, and neoc "crypto.luau".
		table.insert(texts, (string.gsub(text, "^%./", "")))
	end
	print(`{expression} => {if results[1] then "" else "error: "}{table.concat(texts, ", ")}`)
end

-- What there is.
for _, module in { crypto, crypto.hash, crypto.secretbox, crypto.password } :: { any } do
	local names = {}
	for name, value in module do
		table.insert(names, `{name}: {typeof(value)}`)
	end
	table.sort(names)
	print(`{table.concat(names, " ")} => frozen: {table.isfrozen(module)}, {getmetatable(module)}`)
end

-- Digests, around the size of a block of each function.
local function bytes(size: number): string
	local all = table.create(size)
	for place = 1, size do
		all[place] = string.char((place * 7 + size) % 256)
	end
	return table.concat(all)
end
local HASHES = { "md5", "sha1", "sha256", "sha512", "blake2b256" }
for _, name in HASHES do
	for _, size in { 0, 1, 55, 56, 63, 64, 65, 111, 112, 127, 128, 129, 1000 } do
		local message = bytes(size)
		show(`digest({name}, {size} bytes)`, digest, hash[name], message)
		show(`digest({name}, a buffer of {size} bytes)`, digest, hash[name], buffer.fromstring(message))
	end
	show(`digest({name}, 1.50)`, digest, hash[name], 1.50)
	show(`{name} == {name}`, function() return hash[name] == hash[name], hash[name] == hash.sha1 end)
	show(`{name} as a time`, function() return task.wait(hash[name]) < 10 end)
	show(`task.delay({name}, print)`, task.delay, hash[name], print)
	show(`getmetatable({name})`, getmetatable, hash[name])
	show(`{name}.name`, function() return hash[name].name end)
end

-- Boxes that libsodium sealed, with the bytes 0 to 31 as the key and 0 to 23 as the nonce.
local KEY, NONCE = buffer.create(32), buffer.create(24)
for place = 0, 31 do
	buffer.writeu8(KEY, place, place)
	if place < 24 then buffer.writeu8(NONCE, place, place) end
end
local BOXES = {
	"28fd82cd7386c5471a24d8ad2a525b6e",
	"31311de32c561992172d53b0997008405f",
	"2b789bd844b68b50d1f29c056c4bae2841d9157bfc88eb40ec62ea521bf5cb1fdd33db7b2797862fd06cb248b62d50",
	"ca82dbdaa847053ff665986f867ace727ed8167afb89e841e363e9531cf4c81ec232d87a2096852edf6db149b12c5318",
	"6d3c9dd4c8d8cea2cb7017376d656c677fd71779fa8ee942e25ce8501df3c91dc33dd9792191842dde72b04ab02b521b82",
	"64b98d96cd52bc45d96031f5264dcb9d1eb8761a9ba9c861c34309b3fc14e83ee212f81a40f6e50eff4d916951ccb3f8a3fcdbe079f3bf53e1d286f40e1d29cab3d6f63a5f24668e74d0f160fe8a650c",
	"6e841ed18ddf0a3690f01d258abf3dca3a944a36474d2c85279f258fd0308c5a867ea4367cd2c1ea1bb17db57de897dcc790a78c25d79b77c50e6a08e2f90dee97faaa56234002aa50ecddbc126e81e8f8abcd20455187b84891eba0b20c0e0f6248705222a9903d55eb44ebcad411538551169f",
}
for _, digits in BOXES do
	local ciphertext = from_hex(digits)
	local size = buffer.len(ciphertext)
	show(`open({size} bytes)`, secretbox.open, { ciphertext = ciphertext, nonce = NONCE, key = KEY })
	for _, place in { 0, 8, size - 1 } do
		local changed = from_hex(digits)
		buffer.writeu8(changed, place, bit32.bxor(buffer.readu8(changed, place), 1))
		show(`open({size} bytes, byte {place} changed)`, secretbox.open, { ciphertext = changed, nonce = NONCE, key = KEY })
	end
end
for size = 0, 17 do
	show(`open({size} zeros)`, secretbox.open, { ciphertext = buffer.create(size), nonce = NONCE, key = KEY })
end

-- What is random only shows its size, and that it opens again.
show("keygen()", function()
	local key = secretbox.keygen()
	return type(key), buffer.len(key), hex(key) == hex(secretbox.keygen())
end)
for _, size in { 0, 1, 31, 32, 33, 1000 } do
	local message = bytes(size)
	for _, given in { message, buffer.fromstring(message) } :: { any } do
		show(`seal(a {type(given)} of {size} bytes)`, function()
			local box, with_key = secretbox.seal(given), secretbox.seal(given, KEY)
			local names = {}
			for name, value in box do
				table.insert(names, `{name}: {buffer.len(value)}`)
			end
			table.sort(names)
			return table.concat(names, " "), table.isfrozen(box), with_key.key == KEY,
				buffer.tostring(secretbox.open(box)) == message, buffer.tostring(secretbox.open(with_key)) == message,
				hex(box.nonce) == hex(with_key.nonce)
		end)
	end
end

-- Wrong arguments, and which of two errors comes first.
local VALUES = {
	{ "nil", nil },
	{ "true", true },
	{ "2", 2 },
	{ "'text'", "text" },
	{ "{}", {} },
	{ "print", print },
	{ "an empty buffer", buffer.create(0) },
	{ "newproxy(true)", newproxy(true) },
	{ "a duration", time.duration.seconds(3) },
	{ "an instant", time.now() },
	{ "md5", hash.md5 },
} :: { { any } }
local RIGHT = { ciphertext = from_hex(BOXES[2]), nonce = NONCE, key = KEY } :: any
for _, one in VALUES do
	local name, value = one[1], one[2]
	show(`digest({name}, 'text')`, digest, value, "text")
	show(`digest({name}, nil)`, digest, value, nil)
	show(`digest(md5, {name})`, digest, hash.md5, value)
	show(`seal({name}, nil)`, secretbox.seal, value, nil)
	show(`seal({name}, a short key)`, secretbox.seal, value, buffer.create(31))
	show(`seal('text', {name})`, secretbox.seal, "text", value)
	show(`open({name})`, function() return secretbox.open(value) end)
	for _, part in { "ciphertext", "nonce", "key" } do
		local box = table.clone(RIGHT)
		box[part] = value
		show(`open with {part} = {name}`, secretbox.open, box)
	end
	show(`open with only ciphertext = {name}`, secretbox.open, { ciphertext = value })
	show(`verify({name}, 'text')`, password.verify, value, "text")
	show(`verify({name}, nil)`, password.verify, value, nil)
	show(`verify(128 zeros, {name})`, password.verify, buffer.create(128), value)
	if type(value) ~= "string" and type(value) ~= "number" then
		show(`password.hash({name})`, password.hash, value)
	end
end
for _, one in { { "3 s", time.duration.seconds(3) }, { "now", time.now() }, { "md5", hash.md5 } } :: { { any } } do
	local name, value, md5 = one[1], one[2], hash.md5
	show(`{name} + md5`, function() return value + md5 end)
	show(`md5 + {name}`, function() return md5 + value end)
	show(`{name} - md5`, function() return value - md5 end)
	show(`md5 - {name}`, function() return md5 - value end)
	show(`{name} * md5`, function() return value * md5 end)
	show(`md5 / {name}`, function() return md5 / value end)
	show(`{name} == md5`, function() return value == md5 end)
	show(`{name} < md5`, function() return value < md5 end)
	show(`md5 <= {name}`, function() return md5 <= value end)
end
show("seconds(md5)", time.duration.seconds, hash.md5)
show("since(md5)", time.since, hash.md5)
for size = 0, 3 do
	local arguments = table.create(size, "text")
	for _, f in { "seal", "open", "keygen" } do
		if f == "seal" and size == 1 or f == "keygen" and size == 0 then continue end
		show(`{f} with {size} arguments`, secretbox[f], table.unpack(arguments, 1, size))
	end
	show(`digest with {size} arguments`, digest, table.unpack(arguments, 1, size))
	show(`verify with {size} arguments`, password.verify, table.unpack(arguments, 1, size))
	if size ~= 1 then
		show(`password.hash with {size} arguments`, password.hash, table.unpack(arguments, 1, size))
	end
end
show("seal('text', nil, nil)", secretbox.seal, "text", nil, nil)
show("keygen(nil)", secretbox.keygen, nil)
for _, sizes in { { 31, 24, 21 }, { 33, 24, 21 }, { 0, 24, 21 }, { 32, 23, 21 }, { 32, 25, 21 }, { 32, 0, 21 }, { 31, 23, 21 }, { 31, 24, 1 }, { 32, 23, 1 } } do
	local box = { key = buffer.create(sizes[1]), nonce = buffer.create(sizes[2]), ciphertext = buffer.create(sizes[3]) }
	show(`open with a key of {sizes[1]}, a nonce of {sizes[2]} and {sizes[3]} bytes`, secretbox.open, box)
end
for _, size in { 0, 31, 33 } do
	show(`seal('text', a key of {size})`, secretbox.seal, "text", buffer.create(size))
end
-- At the line of the script if it calls the function itself.
show("line of a wrong key", function() return secretbox.seal("text", buffer.create(1)) end)
show("line of a missing key", function() return secretbox.seal("text", nil) end)
show("line of too many arguments", function() return digest(1, 2, 3) end)
show("line of a wrong hash function", function() return digest("md5", "text") end)
show("line of a short ciphertext", function()
	return secretbox.open({ ciphertext = buffer.create(1), nonce = NONCE, key = KEY })
end)

-- A box can have a metatable, which sees in which order its parts are read.
local function reading(parts: any): any
	return setmetatable({}, {
		__index = function(_, name)
			if parts[name] == nil then error(`no {name}`, 0) end
			return parts[name]
		end,
	})
end
show("open with __index", secretbox.open, reading(RIGHT))
show("open with __index and no key", secretbox.open, reading({ ciphertext = 1, nonce = 2 }))
show("open with __index and no nonce", secretbox.open, reading({ ciphertext = 1, key = 2 }))
show("open with __index and nothing", secretbox.open, reading({}))
for _, problem in { "@lute/crypto.luau:7: missing key", "missing key" } do
	local box = setmetatable({}, { __index = function() error(problem, 0) end })
	show(`open with __index that raises {problem}`, secretbox.open, box)
end
show("open with __index that is a number", secretbox.open, setmetatable({}, { __index = 5 }))

-- The result has no room in a buffer, which comes before a wrong key.
local too_large = buffer.create(2 ^ 30 - 15)
show("seal(2^30 - 15 bytes)", secretbox.seal, too_large)
show("seal(2^30 - 15 bytes, a short key)", secretbox.seal, too_large, buffer.create(1))
show("line of too many bytes", function() return secretbox.seal(too_large) end)

-- Texts that are a hash of "pears" for libsodium, or nearly so.
local HASHES_OF_PASSWORDS = {
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE",
	"$argon2i$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$nnRG81hinQ18B+ugxY2tMNYrcAh/5QOtTur0Jb/MGmE",
	"$argon2i$v=19$m=64,t=3,p=1$MDEyMzQ1Njc4OWFiY2RlZg$Tcz7dGsS2NQoapzn2FBnUp+xsaiTkjYo2dCuwiO3s0I",
	"$argon2d$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$ioPWQRCQB+pTeK0lUSNsfX2p7GftvVeX2GoXjKGDV0w",
	"$argon2id$v=16$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$eqPtNJ2/5poUTeIZSYayiNhImht1UxAJSdhjx/KCiAE",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$SNGrMA",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$N/zP8Fx24F4",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$L/V/5LthY5SF5w",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$/clQnCJsqIShLcKw",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$3Lfupu33liD+oyxiyMH6",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$x54WqqCccMpx0FPNMHXAIA",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$W8N9odIe5VYOPSn5q8gZnKI",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$nMBQWTtpCVbDHfqSb2oh32ZRWigQPsxL",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$oICf06xyV2EdWfo+BBFCFth5AXrfdKbuW4CYKtFqTg",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$JY5sS5yDu3wAlGKwx5mmZaqwWI8c+mievBIjAb/YFqwS",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$zhWT6W4eq63G9JVaQiGextN1WTtt2sarjncfAAQPGAxTGH/+9ZT46tDNflk/TVw0",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$tG3rFbEUFqVZ8w1M7N5b7elCLJ4XWjhoNvSU+5+ivSCSZGDXULn2erItcCiGQktFV7/Dbltrb+Rm+iNlqrkL",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$Sm6y+ka0JAj38fIecxq0NRkvKwTk/c1zTueATjWYE2ZaGN/BZKAhEMcX8YMszmJsbAlLfkqmpyhK4Dr82K7zVA",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$TbPkSObGsvf+y+1VFmp+sv6bSjzijoXvpe8r8d+lqNZEeYZx8ch5d0oMmB5ikSoeFzK+ZqIcqygEI5MCGI4pR+c",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$vgGWgGDk9rlrvq5soAr1irE0jEI4BWLmdJyfVFAMEEJszhveXEkMB9+dYMq0IOSg7dC6CgfylLID1YJgxw8dCmLRn5gwiESf",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$wuQxLXPB2Euwz2dyckQgRqKN+FQiaB8esLYSqGpPIQ9WY7VBcKFeogvauakRim0x3hXowYj0NOq9LyoW0XDG1yzqoNl9E2XT//bwv+yDrC6V2vFGJu5BSHhkWS+2MYCdV0e83A",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$L34KguaA+2obIXmkFccj6WEZHaEMxaROG7xUL/N8YQcOZo9IrFANUFu/dFGA9LmTPHW9bN+mMmUdXkOcwY1+sZ8ke7NWP/Zzez4ijSKA8XvVSaessh70Ob4a6R3601KP2fD+AnSyb/x1TfbGhy8WhEDX+ZzvUZ5XzXn1iLN0oS8",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc$xXnoHE+QkXyhRHH5uiYYqRycMseKWFxG6oFIbwC6Fmo",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4$Frw1SpJvJxHqh1ZjOiPqiXBovlS0JJWXd5XS+D6Ab0w",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWE$qOpne2HoJTgUja3xfC4XjzU1INZgLSP9rUbsm+4mSl8",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFi$9cRvm4kPZh4CszE5yFXQ2OYHEK/YxRFCFk6RuRNf8Uc",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2Rl$BI+adlMygCIIx7ejo1lht1s+62gJbnwXlahxcgEBJzs",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZjA$mTiA3+aQhOmrUsZIpZBLyVf+f98aeCXVPFKNx07FkjA",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3$DCX6fUc3C4tk0g+mwUJOOKb0vR7rh8lYlClbFwoYEfk",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY$DBvUgXnNCrbTbSQ6UFxH85pBsgUdoE6t5Hn6MqXDQbk",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWYw$fiTeU5l+LgnSHMaby1RwIRp+N4NbPO9krzQcBMaj/HY",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWYwMTIz$yU5ZB2pglk/jXScC2Tz2ShLTuOixOT/0sNB8tXJ52is",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWYwMTIzNDU2Nzg5YWJjZGVm$knmmCxEyQdB8V7P60vHnho3KEOXjqbzsdl5w0dV1r7s",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWYwMTIzNDU2Nzg5YWJjZGVmMA$s4xvTKm/UNCf2/mqr4JF/zpfYJaSxLHPEV/DRr3SbYM",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWYwMTIzNDU2Nzg5YWJjZGVmMDEyMzQ1Njc4OWFiY2RlZg$Q5z3275a26tVa9dWhSuwoRXG49gCNnZVP2ZY0mKb+Mw",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWYwMTIzNDU2Nzg5YWJjZGVmMDEyMzQ1Njc4OWFiY2RlZjA$EGplwaNIwnvAw9FDNOnjpGk9+1iInRy5auP2x+VEY4c",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWYwMTIzNDU2Nzg5YWJjZGVmMDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY$OFiKJNuaJ7KDODMXaRkeyuzyLZajG2v95nKmRV82FjI",
	"$argon2id$v=19$m=64,t=1,p=2$MDEyMzQ1Njc4OWFiY2RlZg$UnWpp7uYBPgMhi3boUb1dyJWhLCR3BnzWXq/MCj1scQ",
	"$argon2id$v=19$m=64,t=1,p=3$MDEyMzQ1Njc4OWFiY2RlZg$SbPb69DIiGkU2fPSMvT7tHBy49Q4fabS6fhTKW6pbZg",
	"$argon2id$v=19$m=64,t=1,p=4$MDEyMzQ1Njc4OWFiY2RlZg$Crag96GNExPIDmp7I56GPX7nlxW8cjjiy0nxvMZIVM0",
	"$argon2id$v=19$m=8,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$stCMTcDpLp9uLY2jzeQbYizrcNqnz94nK9XQNziR9p4",
	"$argon2id$v=19$m=9,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$+P4dlfSnPRLQxDEraoEkmME1eGeA5XBhtIqkMWcdhnQ",
	"$argon2id$v=19$m=15,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$PSc2KaSgCDPWKVXb7Pn8gPFECd69pP4codRljkdAue4",
	"$argon2id$v=19$m=63,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$en25lMxXwPjcN2OROWwnpk9zNblVaVxIBoIqDLaiGiM",
	"$argon2id$v=19$m=65,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$zAhN+b+nM9SnYUxMsWutjCrU7Ydu3+qSa4AczBrMb5k",
	"$argon2id$v=19$m=1000,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$ELWwS+H9dr1i0GSBDpKFnCJg4yCgia16ZjJfhvZwbhA",
	"$argon2id$v=19$m=16,t=1,p=2$MDEyMzQ1Njc4OWFiY2RlZg$7zsGK139uzSoIhrwF81Y9oOjCIEuTVnBuoNqx8yklbA",
	"$argon2id$v=19$m=064,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE",
	"$argon2id$v=19$m=64,t=01,p=1$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE",
	"$argon2id$v=19$m=+64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE",
	"$argon2id$v=19$t=1,m=64,p=1$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE",
	"$argon2id$v=19$m=64,t=1,p=1,data=AAAA$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE",
	"$argon2id$v=19$m=64,t=1,p=1,keyid=AAAA$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE",
	"$argon2id$v=19$m=64,t=1$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE",
	"$argon2id$v=19$m=0,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE",
	"$argon2id$v=19$m=7,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE",
	"$argon2id$v=19$m=64,t=0,p=1$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE",
	"$argon2id$v=19$m=64,t=1,p=0$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE",
	"$argon2id$v=19$m=64,t=1,p=9$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE",
	"$argon2id$v=19$m=4294967296,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE",
	"$argon2id$v=19$m=99999999999999999999999,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETEx",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE$",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE$AAAA",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE=",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE ",
	" $argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE",
	"argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE",
	"$Argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE",
	"$argon2id$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE",
	"$argon2id$v=20$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE",
	"$argon2id$v=019$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETF",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZx$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE",
	"$argon2id$v=19$m=64,t=1,p=1$$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$",
	"$argon2id$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkET",
	"$argon2id$v=19$m=64,t=1,p=1$//79//79//79//79//79YQ$Okn8Wmt4MTcRlDOFbYX0nALn7DY2vDTohTDH3QFRDaw",
	"$argon2id$v=19$m=64,t=1,p=1$__79__79__79__79__79YQ$Okn8Wmt4MTcRlDOFbYX0nALn7DY2vDTohTDH3QFRDaw",
	"$argon2id$v=19$m=64,t=1,p=1$abc.def-ghijklmnopqrs$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE",
	"$argon2id30$v=19$m=64,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE",
	"$argon2id$v=19$m=64,t=9,p=1$MDEyMzQ1Njc4OWFiY2RlZg$G0ENB7nks3sfv8WV4fZdGKOUkC3Y8rmQarYqfKEJ/oI",
	"$argon2i$v=19$m=8,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$RiUpY4FxSGw/AEdM22hFOylbqAZi6EXVaCZgjh4/KYc",
	"$argon2id$v=19$m=8,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$FlDfIE/o1qOkktzFIw/bdg",
	"$argon2id$v=19$m=8,t=1,p=1$MDEyMzQ1Njc$crYCurZzXxd/fjusQc544wiNXC8a/jOk5WfsYNW7XsY",
	"$argon2id$v=19$m=8,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$qM/E2gSXsfQ1UdQyLd5aHet0JoEIGulHb9q6GbAlgbK/oNWZIksuNNh+CVjxQtatzGtUIO0dyFtt09krWjxGZYU",
	"$argon2id$v=19$m=8,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWYwMTIzNDU2Nzg5YWJjZGVmMA$v1xgoqs14FGTGAuz0uCbo2agtjgud65TUj5zDVSECRw",
	"$argon2d$v=19$m=8,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$6Iy68CliakdpoNAnofO/tGmfBQ7y6/olLLtF/2XkcJM",
	"$argon2id$v=19$m=8,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$A9XgK3a37DhMEfOYi72i",
	"",
	"pears",
	"$argon2id$v=19$m=8,t=1,p=1$cAStl2ExHaL92LUGnotERA",
	"$argon2id$v=19$m=8,t=1,p=1$cAStl2ExHaL92LUGnotERA$",
	"$argon2id$v=19$m=8,t=1,p=1$$CsiOZO7VchTHwEHsN+ee3quu7YJ49AUpGmQ2USqABgM",
	"$argon2id$v=16$m=8,t=1,p=1$cAStl2ExHaL92LUGnotERA$CsiOZO7VchTHwEHsN+ee3quu7YJ49AUpGmQ2USqABgM",
	"$argon2id$m=8,t=1,p=1$cAStl2ExHaL92LUGnotERA$CsiOZO7VchTHwEHsN+ee3quu7YJ49AUpGmQ2USqABgM",
	"$argon2id$v=19$m=8,t=1,p=1$cAStl2ExHaL92LUGnotERA$CsiOZO7VchTHwEHsN+ee3quu7YJ49AUpGmQ2USqABgM",
	"$argon2id$v=19$m=8,t=1$cAStl2ExHaL92LUGnotERA$CsiOZO7VchTHwEHsN+ee3quu7YJ49AUpGmQ2USqABgM",
	"$argon2id$v=19$t=1,m=8,p=1$cAStl2ExHaL92LUGnotERA$CsiOZO7VchTHwEHsN+ee3quu7YJ49AUpGmQ2USqABgM",
	"$argon2id$v=19$m=8,t=1,p=1,keyid=Zm9v$cAStl2ExHaL92LUGnotERA$CsiOZO7VchTHwEHsN+ee3quu7YJ49AUpGmQ2USqABgM",
	"$argon2id$v=19$m=08,t=1,p=1$cAStl2ExHaL92LUGnotERA$CsiOZO7VchTHwEHsN+ee3quu7YJ49AUpGmQ2USqABgM",
	"$argon2id$v=19$m=+8,t=1,p=1$cAStl2ExHaL92LUGnotERA$CsiOZO7VchTHwEHsN+ee3quu7YJ49AUpGmQ2USqABgM",
	"$argon2id$v=19$m=7,t=1,p=1$cAStl2ExHaL92LUGnotERA$CsiOZO7VchTHwEHsN+ee3quu7YJ49AUpGmQ2USqABgM",
	"$argon2id$v=19$m=8,t=0,p=1$cAStl2ExHaL92LUGnotERA$CsiOZO7VchTHwEHsN+ee3quu7YJ49AUpGmQ2USqABgM",
	"$argon2id$v=19$m=8,t=1,p=0$cAStl2ExHaL92LUGnotERA$CsiOZO7VchTHwEHsN+ee3quu7YJ49AUpGmQ2USqABgM",
	"$argon2id$v=19$m=4294967296,t=1,p=1$cAStl2ExHaL92LUGnotERA$CsiOZO7VchTHwEHsN+ee3quu7YJ49AUpGmQ2USqABgM",
	"argon2id$v=19$m=8,t=1,p=1$cAStl2ExHaL92LUGnotERA$CsiOZO7VchTHwEHsN+ee3quu7YJ49AUpGmQ2USqABgM",
	"$argon2id$v=19$m=8,t=1,p=1$cAStl2ExHaL92LUGnotERA$CsiOZO7VchTHwEHsN+ee3quu7YJ49AUpGmQ2USqABgM=",
	"$argon2id$v=19$m=8,t=1,p=1$cAStl2ExHaL92LUGnotERA$CsiOZO7VchTHwEHsN+ee3quu7YJ49AUpGmQ2USqABgM$",
	"$argon2id$v=19$m=8,t=1,p=1$cAStl2ExHaL92LUGnotERA$CsiOZO7VchTHwEHsN+ee3quu7YJ49AUpGmQ2USqABgN",
}
for _, one in HASHES_OF_PASSWORDS do
	local text = buffer.create(128 + #one)
	buffer.writestring(text, 0, one)
	show(`verify({one})`, password.verify, text, "pears")
	show(`verify({one}, another)`, password.verify, text, "plums")
end
-- What is behind the first 0 does not count.
local behind = buffer.fromstring(HASHES_OF_PASSWORDS[1] .. "\0pears")
show("verify with bytes behind the 0", password.verify, behind, "pears")

-- The table with the hash functions can be changed. Nothing but it refers to `sha256` here, and it stays.
setmetatable(hash, { __mode = "v" })
for _ = 1, 50 do
	local garbage = {}
	for place = 1, 1000 do garbage[place] = {} end
end
show("sha256 after collecting garbage", function() return type(hash.sha256), digest(hash.sha256, "pears") end)
