local io = require("@lute/io")
for i = 1, 4 do local ok, t = pcall(io.read) print(ok, if #t > 100 then #t else string.format("%q", t)) end
