-- `resolveModule` with links: no module is behind one, and no configuration. And from relative scripts. Only for Unix, because Lute follows links on
-- Windows, and a `\` starts at a root there.
-- `luau-resolve-links-expected.txt` is what Lute 1.0.0 printed, `luau-resolve-links-differences.txt` where neoc differs, and `lute_reference.rs`
-- compares. To make `luau-resolve-links-expected.txt` again, with Lute 1.0.0 for Linux on x86-64:
--   TMPDIR=$(mktemp -d) lute luau-resolve-links.luau >luau-resolve-links-expected.txt
local fs = require("@lute/fs")
local luau = require("@lute/luau")
local files = require("./resolve-files")
local ROOT, try = files.ROOT, files.try

files.make({
	["/shop/main.luau"] = "",
	["/shop/pears.luau"] = "",
	["/shop/fruit/plums.lua"] = "",
	["/shop/deep/.luaurc"] = [[{ "aliases": { "near": "./inner" } }]],
	["/settings/.config.luau"] = [[return { luau = { aliases = { near = "./sub" } } }]],
	["/settings/sub/main.luau"] = "",
})
fs.symlink(ROOT .. "/shop/pears.luau", ROOT .. "/shop/link.luau")
fs.symlink(ROOT .. "/shop/fruit", ROOT .. "/shop/linked")
fs.symlink(ROOT .. "/shop/deep/.luaurc", ROOT .. "/settings/sub/.luaurc")

for _, path in { "./link", "./linked", "./linked/plums" } do
	try(path, "@" .. ROOT .. "/shop/main.luau")
end
try("@self", "@" .. ROOT .. "/shop/link.luau")
try("@near", "@" .. ROOT .. "/settings/sub/main.luau")

-- These are in the folder that this runs in. `@std` and `~` are folders like any other here.
for _, script in {
	"luau-resolve.luau",
	"./luau-resolve.luau",
	"none/../luau-resolve.luau",
	"\\luau-resolve.luau",
	"none/../\\luau-resolve.luau",
	"@std/luau.luau",
	"none/../@std/luau.luau",
	"none/../~/luau-resolve.luau",
} do
	local _, answer = pcall(luau.resolveModule, "./time", "@" .. script)
	print(`./time from {script} => {string.match(answer, "[^/]*$")}`)
end
