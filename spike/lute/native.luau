return (nil :: any) :: {
    exists: (string) -> boolean,
    task: {
        spawn: (thread | (...any) -> ...any, ...any) -> thread,
        defer: (thread | (...any) -> ...any, ...any) -> any,
        delay: (number, thread | (...any) -> ...any, ...any) -> thread,
        wait: (number?) -> number,
    },
}
