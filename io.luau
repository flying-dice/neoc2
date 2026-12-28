local io, process = require("@lute/io"), require("@lute/process")
local function why(...) print((select(2, pcall(function(...) return io.write(...) end, ...)))) end
for _, v in { true, {}, print, buffer.create(1), vector.zero } :: {any} do why(v) why("a", v) end
why("a", nil) why(nil) print(pcall(io.write)) print(pcall(io.write, "")) print(pcall(io.write, "a", 1, 1.5, "\n")) print(pcall(io.write, "x\0y\n"))
if process.args[2] ~= "child" then
for _, input in { "printf 'a\\nb\\n'", "printf ''", "printf 'a\\0b'", "(printf a; sleep 0.3; printf b)", "head -c 200000 /dev/zero | tr '\\0' x" } do
 local lute = process.execPath()
 local r = process.system(input .. " | " .. lute .. " " .. (if string.find(lute, "neoc") then "-A " else "") .. "io2.luau", { system = "bash" })
 print(input, r.stdout, r.stderr, r.exitcode)
end end
