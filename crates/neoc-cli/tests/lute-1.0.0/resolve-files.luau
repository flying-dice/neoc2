-- For `luau-resolve.luau`, `luau-resolve-links.luau` and `luau-types.luau`: makes the files, because a few of the names cannot be in a repository, and
-- prints what `resolveModule` finds. They are in a new folder, which `lute_reference.rs` puts where neoc reads no configuration above it. Lute does, so when it makes
-- the expected output, there must be none.
local fs = require("@lute/fs")
local luau = require("@lute/luau")
local system = require("@lute/system")

local OUTSIDE = string.gsub(system.tmpdir(), "\\", "/") .. "/neoc-resolve-files"
-- Some paths go up to two folders above it.
local ROOT = OUTSIDE .. "/folder/root"

local function write(path: string, text: string)
	local file = fs.open(path, "w+")
	fs.write(file, text)
	fs.close(file)
end

local made = { [OUTSIDE] = true }
local function make_folder(path: string)
	if not made[path] then
		make_folder(string.match(path, "^(.*)/") :: string)
		fs.mkdir(path)
		made[path] = true
	end
end

-- The text of each, by its path below `ROOT`. One that ends in `/` is an empty folder.
local function make(files: { [string]: string })
	-- An error if it is there already, so nobody loses files.
	fs.mkdir(OUTSIDE)
	-- Otherwise a configuration of the user could have one of these aliases, somewhere above.
	write(OUTSIDE .. "/.luaurc", [[{ "aliases": { "near": "./folder", "std": "./folder", "lute": "./folder" } }]])
	for name, text in files do
		local folder, file = string.match(ROOT .. name, "^(.*)/([^/]*)$")
		make_folder(folder :: string)
		if file ~= "" then
			write(ROOT .. name, text)
		end
	end
end

local function with_names(text: string): string
	for _, folder in { { name = "ROOT", path = ROOT }, { name = "OUTSIDE", path = OUTSIDE } } do
		local start, finish = string.find(text, folder.path, 1, true)
		if start then
			return string.sub(text, 1, start - 1) .. folder.name .. string.sub(text, finish + 1)
		end
	end
	return text
end

-- The answer is a path or an error. As in Lute, it is empty for a module that is several files.
local function try(path: string, script: string)
	local _, answer = pcall(luau.resolveModule, path, script)
	print(`{with_names(path)} from {with_names(script)} => {with_names(answer)}`)
end

return { ROOT = ROOT, make = make, try = try }
