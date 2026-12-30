export type Bytecode = { read bytecode: string }
export type Span = { read beginLine: number, read beginColumn: number, read endLine: number, read endColumn: number }
export type Seedling = { ticket: (self: Seedling) -> string, cancel: (self: Seedling) -> () }

return (nil :: any) :: {
	neoc: {
		spawn: (f: thread | (...any) -> ...any, ...any) -> thread,
		defer: (f: thread | (...any) -> ...any, ...any) -> any,
		delay: (seconds: number, f: thread | (...any) -> ...any, ...any) -> thread,
		wait: (seconds: number?) -> number,
		resume: (routine: thread, ...any) -> thread,
		defer_self: () -> ...any,
		create_vm: (path: string) -> { [string]: (...any) -> ...any },
		parse: (source: string) -> any,
		parse_expr: (source: string) -> any,
		create_span: (place: Span) -> Span,
		compile: (source: string, options: { [string]: number }?) -> Bytecode,
		load: (bytecode: Bytecode, chunkname: string, env: { [any]: any }?) -> (...any) -> ...any,
		resolve_module: (path: string, fromchunkname: string) -> string,
		type_of_module: (path: string) -> any,
	},
	start: (name: string, milliseconds: number) -> Seedling,
	wait: (ticket: string) -> string?,
	running: () -> number,
	canceled: () -> number,
	tend: (milliseconds: number) -> (),
	tending: () -> number,
	tended: () -> number,
	abandoned: () -> number,
}
