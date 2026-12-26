-- For `luau-resolve.luau` and `luau-resolve-links.luau`: makes the files, because a few of the names cannot be in a repository, and prints what
-- `resolveModule` finds. `lute_reference.rs` gives each script a new folder for temporary files, and removes it.
local fs = require("@lute/fs")
local luau = require("@lute/luau")
local system = require("@lute/system")

local OUTSIDE = string.gsub(system.tmpdir(), "\\", "/")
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
