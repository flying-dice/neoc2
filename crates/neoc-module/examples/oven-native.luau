export type Oven = {
	start: (self: Oven, name: string, ticks: number, milliseconds: number) -> string,
	close: (self: Oven) -> (),
}

return (nil :: any) :: {
	open: () -> Oven,
	wait: (ticket: string) -> string?,
	cancel: (ticket: string) -> boolean,
	closed: () -> number,
	baked: () -> number,
}
