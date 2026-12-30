export type Opening = {
	ticket: (self: Opening) -> string,
	poll: (self: Opening) -> Hive?,
	cancel: (self: Opening) -> (),
}
export type Gathering = {
	ticket: (self: Gathering) -> string,
	poll: (self: Gathering) -> string?,
	cancel: (self: Gathering) -> (),
}
export type Closing = {
	ticket: (self: Closing) -> string,
	poll: (self: Closing) -> boolean,
	cancel: (self: Closing) -> (),
}
export type Hive = {
	gather: (self: Hive, ticks: number) -> Gathering,
	close: (self: Hive) -> Closing,
}

return (nil :: any) :: {
	open: (name: string) -> Opening,
	wait: (ticket: string) -> boolean,
	spawn: (f: thread | (...any) -> ...any, ...any) -> thread,
	defer: (f: thread | (...any) -> ...any, ...any) -> any,
	opened: () -> number,
	closed: () -> number,
	unfinished: () -> number,
	strays: () -> number,
}
