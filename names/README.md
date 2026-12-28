# How Lute 1.0.0 names scripts (recorded 2026-12-26, Linux)

- A script started by a relative path, and the modules it reaches by relative paths or relative aliases, are named from the current folder with ./ or ../ in front, without . and .. inside.
- Started by a whole path: all have whole paths.
- An alias with a whole path or ~ gives a whole path, and what that module requires has whole paths too.
- A module keeps the name of the way it was first loaded.
- lute x finds x.luau, lute folder runs folder/init.luau (named ./folder/init.luau); folder/init without a suffix is an error.
- neoc on main: names inside the current folder have no ./, all others are whole.
