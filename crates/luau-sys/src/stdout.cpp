// `stdout` is a macro, with another name behind it on every system, so Rust cannot use it.

#include <stdio.h>

#ifdef _WIN32
#define flockfile _lock_file
#define funlockfile _unlock_file
#endif

// Writes a line in one piece, also if several threads do this.
extern "C" void write_line(const char* const* texts, const size_t* sizes, size_t count)
{
    flockfile(stdout);
    for (size_t i = 0; i < count; ++i)
    {
        if (i > 0)
            fputc('\t', stdout);
        fwrite(texts[i], 1, sizes[i], stdout);
    }
    fputc('\n', stdout);
    funlockfile(stdout);
}

extern "C" void lock_output()
{
    flockfile(stdout);
    flockfile(stderr);
}

extern "C" void unlock_output()
{
    funlockfile(stderr);
    funlockfile(stdout);
}

extern "C" void flush_stdout()
{
    fflush(stdout);
}
