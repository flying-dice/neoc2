export type Bytecode = { read bytecode: string }

return (nil :: any) :: {
	neoc: {
		spawn: (f: thread | (...any) -> ...any, ...any) -> thread,
		defer: (f: thread | (...any) -> ...any, ...any) -> thread,
		delay: (seconds: number, f: thread | (...any) -> ...any, ...any) -> thread,
		wait: (seconds: number?) -> number,
		create_vm: (path: string) -> { [string]: (...any) -> ...any },
		compile: (source: string, options: { [string]: number }?) -> Bytecode,
		load: (bytecode: Bytecode, chunkname: string, env: { [any]: any }?) -> (...any) -> ...any,
		resolve_module: (path: string, fromchunkname: string) -> string,
		type_of_module: (path: string) -> any,
	},
	start: (name: string, milliseconds: number) -> string,
	wait: (ticket: string) -> string?,
	cancel: (ticket: string) -> boolean,
	running: () -> number,
	canceled: () -> number,
}
