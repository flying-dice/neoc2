-- Prints the errors of `@lute/fs` for files, folders, modes and wrong arguments, a line for each. `fs-errors-expected.txt` is what Lute 1.0.0
-- printed, `fs-errors-differences.txt` where neoc differs, and `lute_reference.rs` compares. To make `fs-errors-expected.txt` again, with
-- Lute 1.0.0 for Linux on x86-64:
--   lute fs-errors.luau >fs-errors-expected.txt
-- A closed handle is not here: Lute reads freed memory then, and crashes. Feature 013 has it.
local fs = require("@lute/fs")
local system = require("@lute/system")

local root = `{system.tmpdir()}/neoc_fs_errors_{math.random(2 ^ 30)}`
fs.mkdir(root)
-- `string.gsub` looks for a pattern, in which `-` and others have a meaning.
local root_as_pattern = string.gsub(root, "%p", "%%%0")
local missing, folder, file = `{root}/missing`, `{root}/folder`, `{root}/file`
fs.mkdir(folder)
fs.close(fs.open(`{folder}/inside`, "w"))
fs.close(fs.open(file, "w"))

local function show(name: string, action: (...any) -> ...any, ...: any)
	local ok, problem = pcall(action, ...)
	local text = if type(problem) == "string" then (string.gsub(problem, root_as_pattern, "ROOT")) else ""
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

-- Wrong arguments. The script calls these from a function, so that a line is in front where Lute puts one. Lute writes `./` before the name of
-- the script.
local function show_call(name: string, action: () -> ...any)
	local ok, problem = pcall(action)
	local text = if type(problem) == "string" then string.gsub(string.gsub(problem, "^%./", ""), root_as_pattern, "ROOT") else type(problem)
	print(`{name} => {if ok then "ok" else "error"}: {text}`)
end
for _, name in { "open", "remove", "type", "exists", "listdir", "rmdir", "mkdir", "link", "symlink", "read", "write", "close" } do
	local action = (fs :: any)[name]
	show_call(`{name}()`, function() action() end)
	show_call(`{name}(nil)`, function() action(nil) end)
	show_call(`{name}(\{})`, function() action({}) end)
	show_call(`{name}(\{ fd = -1, err = 0 })`, function() action({ fd = -1, err = 0 }) end)
	show_call(`{name}(true)`, function() action(true) end)
	show_call(`{name}(missing, nil)`, function() action(missing, nil) end)
	show_call(`{name}(missing, \{})`, function() action(missing, {}) end)
	show_call(`{name}(missing, missing/other, 3)`, function() action(missing, `{missing}/other`, 3) end)
end
show_call("open(3)", function() fs.open(3 :: any) end)
show_call("open(missing, 3)", function() fs.open(missing, 3 :: any) end)
show_call("open(missing, a mode with a zero byte)", function() fs.open(missing, "rq\0w" :: any) end)

-- A path or mode ends at its first zero byte.
show("open(file, r and a zero byte)", function() fs.close(fs.open(file, "r\0q" :: any)) end)
show("open(file, a zero byte)", function() fs.close(fs.open(file, "\0q" :: any)) end)
show("open(missing, a zero byte)", fs.open, missing, "\0q")
show("open(file and a zero byte)", function() fs.close(fs.open(`{file}\0/other`)) end)
for _, name in { "open", "remove", "type", "listdir", "rmdir" } do
	show(`{name}(missing and a zero byte)`, (fs :: any)[name], `{missing}\0/other`)
end
show("exists(a zero byte)", fs.exists, `{missing}\0/other`)
show("mkdir(folder and a zero byte)", fs.mkdir, `{folder}\0/other`)
show("link(missing and a zero byte, link and a zero byte)", fs.link, `{missing}\0/other`, `{root}/link\0/other`)
show("symlink(file and a zero byte, file and a zero byte)", fs.symlink, `{file}\0/other`, `{file}\0/other`)

local written = fs.open(file, "w")
show_call("write(file)", function() (fs.write :: any)(written) end)
show_call("write(file, nil)", function() (fs.write :: any)(written, nil) end)
show_call("write(file, {})", function() (fs.write :: any)(written, {}) end)
show_call("write(file, 3, 4)", function() (fs.write :: any)(written, 3, 4) end)
fs.close(written)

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
