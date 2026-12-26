// `stdout` is a macro, with another name behind it on every system, so Rust cannot use it.

#include <stdio.h>

extern "C" void flush_stdout()
{
    fflush(stdout);
}

extern "C" void hold_stdout()
{
#ifdef _WIN32
    _lock_file(stdout);
#else
    flockfile(stdout);
#endif
}
