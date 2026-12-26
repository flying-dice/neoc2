-- What `resolveModule` finds, from many scripts and by many paths. `luau-resolve-links.luau` has the cases with links. `luau-resolve-expected.txt` is
-- what Lute 1.0.0 printed, `luau-resolve-differences.txt` where neoc differs, and `lute_reference.rs` compares. To make
-- `luau-resolve-expected.txt` again, with Lute 1.0.0 for Linux on x86-64:
--   TMPDIR=$(mktemp -d) lute luau-resolve.luau >luau-resolve-expected.txt
local files = require("./resolve-files")
local ROOT, try = files.ROOT, files.try

-- In Luau, because `.luaurc` cannot have a path with a `"` in it, and the folder for temporary files may have one.
local ALIASES_OF_SHOP = {
	["other-suffix"] = ROOT .. "/shop/pears.lua", suffix = ROOT .. "/shop/pears.luau", ["no-suffix"] = ROOT .. "/shop/pears", folder = ROOT .. "/shop/folder.lua",
	init = ROOT .. "/shop/deep/sub/init.lua", several = ROOT .. "/shop/several.lua", configuration = ROOT .. "/settings/.config.luau",
	["only-suffix"] = ROOT .. "/shop/.luau", up = ROOT .. "/shop/../settings/main", missing = ROOT .. "/shop/none.lua", root = "/",
	near = "./fruit", ["near-suffix"] = "./pears.lua", above = "../settings", bare = "fruit/plums", here = "./", nothing = "",
	back = ".\\fruit", round = "./fruit/../fruit/plums", alias = "@near", ["alias-more"] = "@alias/plums", own = "@self/fruit",
	skipped = "missing/../fruit/plums", ["skipped-up"] = "missing/..//../settings\\main", ["skipped-above"] = "missing/../..", ["up-and-back"] = "../shop/pears",
	["skipped-from-here"] = "./missing/../fruit", ["both-separators"] = ROOT .. "/shop/fruit\\inner/../plums", chain = "@chain0",
}
-- An alias of an alias, 150 times.
for place = 0, 149 do
	ALIASES_OF_SHOP["chain" .. place] = "@chain" .. (place + 1)
end
ALIASES_OF_SHOP.chain150 = "./pears"
local lines = {}
for name, path in ALIASES_OF_SHOP do
	table.insert(lines, string.format("[%q] = %q,", name, path))
end
local FILES = {
	["/shop/.config.luau"] = `return \{ luau = \{ aliases = \{ {table.concat(lines, "\n")} } } }`,
	["/shop/deep/.luaurc"] = [[{ "aliases": { "near": "./inner" } }]],
	-- `/shop/cherries.luau` does not get this one. A file and a folder with one name are ambiguous, and then Lute first looks from the top.
	["/shop/cherries/.luaurc"] = [[{ "aliases": { "near": "./of-the-file" } }]],
	["/settings/.config.luau"] = [[return { luau = { aliases = { near = "./sub" } } }]],
	["/shop/deep/inner/"] = "",
}
for _, file in
	{
		"/shop/main.luau",
		"/shop/pears.luau",
		"/shop/cherries.luau",
		"/shop/fruit/plums.lua",
		"/shop/folder.lua/main.luau",
		"/shop/several.lua",
		"/shop/several.luau",
		"/shop/several/main.luau",
		"/shop/init.luau",
		"/shop/deep/main.luau",
		"/shop/deep/sub/init.luau",
		"/shop/deep/sub/main.luau",
		"/shop/deep/.config/plums.luau",
		"/shop/text",
		"/settings/main.luau",
		"/settings/sub/main.luau",
	}
do
	FILES[file] = ""
end
files.make(FILES)

-- Without `near`, which each script below tries.
local ALIASES = {
	"other-suffix",
	"suffix",
	"no-suffix",
	"folder",
	"init",
	"several",
	"configuration",
	"only-suffix",
	"up",
	"missing",
	"root",
	"near-suffix",
	"above",
	"bare",
	"here",
	"nothing",
	"back",
	"round",
	"alias",
	"alias-more",
	"own",
	"skipped",
	"skipped-up",
	"skipped-above",
	"up-and-back",
	"skipped-from-here",
	"both-separators",
	"chain",
	"NEAR",
	"std",
	"lute",
}
for _, alias in ALIASES do
	try("@" .. alias, "@" .. ROOT .. "/shop/main.luau")
	try("@" .. alias .. "/plums", "@" .. ROOT .. "/shop/main.luau")
end

for _, script in
	{
		"/shop/main.luau",
		"/shop/main",
		"/shop/main.lua",
		"/shop",
		"/shop/",
		"/shop/init.luau",
		"/shop/init",
		"/shop/pears.luau",
		"/shop/cherries.luau",
		"/shop/folder.lua",
		"/shop/folder.lua/main.luau",
		"/shop/several",
		"/shop/several.lua",
		"/shop/several/main.luau",
		"/shop/deep/main.luau",
		"/shop/deep/sub",
		"/shop/deep/sub/main.luau",
		"/shop/deep/.config/plums.luau",
		"/shop/text",
		"/shop/none.luau",
		"/shop/fruit/../main.luau",
		"//shop//./main.luau",
		"\\shop\\main.luau",
		"/settings/main.luau",
		"/settings/.config.luau",
		"/settings/.config.lua",
		"/settings/.config",
		"/settings/sub/main.luau",
		"",
	}
do
	for _, path in
		{
			"@self",
			"@self/fruit",
			"@near",
			"@near/plums",
			"@none",
			"./fruit",
			"./fruit/plums",
			"./fruit//./plums",
			"./fruit/../pears",
			".\\fruit",
			"./pears.luau",
			"./several",
			"./several/main",
			"./init",
			"./.config",
			"./deep/.config/plums",
			"../shop",
			"../settings/.config",
			"./",
			"..",
			"fruit",
			"",
		}
	do
		try(path, "@" .. ROOT .. script)
	end
end

for _, script in { "=" .. ROOT .. "/shop/main.luau", ROOT .. "/shop/main.luau", "" } do
	try("./fruit", script)
end
