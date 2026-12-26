-- The errors of `@lute/fs` for files, folders and modes. The first `=>` of a line ends what was called.
local fs = require("@lute/fs")
local system = require("@lute/system")

local root = `{system.tmpdir()}/neoc_fs_errors_{math.random(2 ^ 30)}`
fs.mkdir(root)
local missing, folder, file = `{root}/missing`, `{root}/folder`, `{root}/file`
fs.mkdir(folder)
fs.close(fs.open(`{folder}/inside`, "w"))
fs.close(fs.open(file, "w"))

local function show(name: string, action: (...any) -> ...any, ...: any)
	local ok, problem = pcall(action, ...)
	local text = if type(problem) == "string" then (string.gsub(problem, root, "ROOT")) else ""
	print(`{name} => {if ok then "ok" else "error"}: {type(problem)} {text}`)
end

for _, mode in { "r", "w", "x", "a", "r+", "w+", "x+", "a+" } do
	show(`open(missing/file, {mode})`, fs.open, `{missing}/file`, mode)
	show(`open(file/file, {mode})`, fs.open, `{file}/file`, mode)
	if mode ~= "r" then
		show(`open(folder, {mode})`, fs.open, folder, mode)
	end
end
show("open(missing)", fs.open, missing)
show("open(missing, r+)", fs.open, missing, "r+")
show("open(file, x)", fs.open, file, "x")
show("open(file, x+)", fs.open, file, "x+")
show("open(file, q)", fs.open, file, "q")
show("open(empty)", fs.open, "")

local reading, writing = fs.open(file, "r"), fs.open(file, "w")
show("read(open to write)", fs.read, writing)
show("write(open to read)", fs.write, reading, "text")
fs.close(reading)
fs.close(writing)
local opened_folder = fs.open(folder, "r")
show("read(folder)", fs.read, opened_folder)
fs.close(opened_folder)

for _, name in { "remove", "type", "exists", "listdir", "rmdir" } do
	local action = (fs :: any)[name]
	show(`{name}(missing)`, action, missing)
	show(`{name}(file/file)`, action, `{file}/file`)
	show(`{name}(empty)`, action, "")
end
show("remove(folder)", fs.remove, folder)
show("listdir(file)", fs.listdir, file)
show("rmdir(file)", fs.rmdir, file)
show("rmdir(folder that is not empty)", fs.rmdir, folder)
show("mkdir(folder)", fs.mkdir, folder)
show("mkdir(file)", fs.mkdir, file)
show("mkdir(missing/folder)", fs.mkdir, `{missing}/folder`)
show("mkdir(file/folder)", fs.mkdir, `{file}/folder`)
show("mkdir(empty)", fs.mkdir, "")
for _, name in { "link", "symlink" } do
	local action = (fs :: any)[name]
	show(`{name}(file, folder)`, action, file, folder)
	show(`{name}(file, file)`, action, file, file)
	show(`{name}(file, missing/link)`, action, file, `{missing}/link`)
	show(`{name}(file, file/link)`, action, file, `{file}/link`)
	show(`{name}(file, empty)`, action, file, "")
end
show("link(missing, link)", fs.link, missing, `{root}/link`)
show("link(folder, link)", fs.link, folder, `{root}/link`)

-- What a script does with an error.
local _, problem = pcall(fs.open, missing)
show("string.find", function()
	return tostring(string.find(problem, "no such file", 1, true) ~= nil)
end)
show("..", function()
	return "failed: " .. problem
end)
show("called in a function", function()
	fs.remove(missing)
end)

fs.remove(`{folder}/inside`)
fs.rmdir(folder)
fs.remove(file)
fs.rmdir(root)
