/* wake: wakes its CPU every 2 ms, and does nothing else. On the unused half of the bench's core, it prevents most of the stalls in
   .journal/2026-12-23-stalls-on-a-reserved-core.md. */
#include <time.h>

int main(void) {
    struct timespec pause = {.tv_nsec = 2000000};
    for (;;) nanosleep(&pause, NULL);
}
