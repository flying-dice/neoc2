-- What does not work yet. Each line says what a script gets. See the list of bugs in ../README.md.
local regex = require("../target/debug/neoc/regex-all/native") :: any
local url = require("../target/debug/neoc/url-all/native") :: any
local chrono = require("../target/debug/neoc/chrono-all/native") :: any
local uuid = require("../target/debug/neoc/uuid-all/native") :: any

local function try(name: string, of: () -> ...any)
	local ok, result = pcall(of)
	print(name, if ok then tostring(result) elseif type(result) == "table" then `{result.code}: {result.message}` else result)
end

try("tostring of an object", function() return (string.gsub(tostring(uuid.Uuid.new_v4()), "0x%x+", "0x...")) end)
try("result that borrows", function() return regex.Regex.new("a"):find_iter("cat") end)
try("result that is a Cow", function() return regex.Regex.new("a"):replace("cat", "o") end)
try("method of a trait", function() return chrono.NaiveDate.from_ymd_opt(2024, 2, 29):month() end)
try("type with a parameter", function() return chrono.DateTime.parse_from_rfc3339("2024-02-29T00:00:00Z") end)
try("error that is ()", function() return url.Url.parse("http://a.b"):set_port(8080) end)
try("constant", function() return uuid.Uuid.NAMESPACE_DNS end)
try("code of a regex error", function() return regex.Regex.new("(") end)
