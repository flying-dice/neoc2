-- The names that scripts and errors show for the files of modules, and the texts of errors when one is loaded. All start at the path that `lute` was
-- started with. `names-expected.txt` is what Lute 1.0.0 printed, and `lute_reference.rs` compares. To make it again, with Lute 1.0.0 for Linux on x86-64:
--   lute names.luau >names-expected.txt
print(debug.info(1, "s"))
for _, path in {
	"./named/shop",
	"named/shop",
	"./named/../named/./shop",
	"../lute-1.0.0/named/shop",
	"./named/fruit",
	"./named/through_aliases",
	"./named/fails",
	"./named/fails_with_table",
	"./named/fails_with_number",
	"./named/fails_below",
	"./named/fails_in_a_function",
	"./named/is_not_luau",
	"./named/gives_nothing",
	"./named/gives_two",
	"./named/waits",
	"./named/is_not_there",
	"@self/named/shop",
	"@nowhere/shop",
	-- Lute cuts its error.
	"./named/" .. string.rep("../named/", 60) .. "gives_nothing",
} do
	print(path, pcall(require, path))
	-- Whether a second time is the same.
	print(path, pcall(require, path))
end
print(debug.traceback())
print(pcall(error, "sold out"))
print(pcall(function()
	error("sold out")
end))
print(debug.info(require("@std/tableext").map, "s"))
