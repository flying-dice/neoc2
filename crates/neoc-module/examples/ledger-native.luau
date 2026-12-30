return (nil :: any) :: {
	neoc: {
		flush_output: () -> (),
		exit: (status: number) -> never,
		read_input: () -> string?,
	},
	say: (line: string) -> (),
	queue: (line: string) -> (),
	hold: (milliseconds: number) -> (),
	hang: () -> (),
}
