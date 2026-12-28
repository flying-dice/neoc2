--!strict
-- The types of the native module. `init.luau` is what scripts use.
export type Fetched = { columns: { string }, rows: { { any } } }

return (nil :: any) :: {
	connect: (url: string) -> string,
	connect_lazy: (url: string) -> string,
	execute: (pool: string, sql: string, parameters: { { value: any } }) -> number,
	execute_raw: (pool: string, sql: string) -> number,
	fetch: (pool: string, sql: string, parameters: { { value: any } }, only_first: boolean) -> Fetched,
}
