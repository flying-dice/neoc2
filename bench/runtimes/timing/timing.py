

def measure():
    import sys
    import time

    times, results = [], set()
    for _ in range(@REPEATS@):
        begin = time.perf_counter_ns()
        results.add(work())
        times.append(time.perf_counter_ns() - begin)
    (result,) = results
    print(result)
    later = sorted(times[len(times) // 2 :])
    middle = (later[(len(later) - 1) // 2] + later[len(later) // 2]) / 2
    print("ns", round(middle), file=sys.stderr)


measure()
