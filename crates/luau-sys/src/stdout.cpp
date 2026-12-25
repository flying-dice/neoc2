// `stdout` is a macro, with another name behind it on every system, so Rust cannot use it.

#include <stdio.h>

// In one piece, also if several threads do this.
extern "C" void write_stdout(const char* text, size_t size)
{
    fwrite(text, 1, size, stdout);
}

extern "C" void flush_stdout()
{
    fflush(stdout);
}
