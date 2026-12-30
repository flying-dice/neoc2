export type Gate = {
	number: (self: Gate) -> number,
	write: (self: Gate, text: string) -> (),
	close: (self: Gate) -> (),
}

export type Claim = { number: (self: Claim) -> number }

return (nil :: any) :: {
	open: () -> Gate,
	claim: (number: number) -> Claim,
	drain: (number: number) -> string,
	report: (number: number) -> (),
	flush_output: () -> (),
}
