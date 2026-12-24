# 2026-12-23: noise of containers and VMs

One Windows 11 PC with an i7-13700K. The VMs have Debian 12 and 2 CPUs. Bursts of 12 to 24 busy threads, up to 3 seconds long, took a third of the
time. `neoc` ran `fib(32)` for 30 seconds, 3 times in each place. "Burst" is the median slowdown while 24 threads were busy.
Every figure is relative to the median of the quiet runs in the same place.

| Where | Burst | Worst run | Mean of all runs | Median of all runs |
|---|---|---|---|---|
| Windows itself | 3.3x | 4.9x | +26 to 35% | +1 to 2% |
| Dev container | 3.9 to 4.9x | 8.7x | +29 to 33% | 0% |
| Hyper-V VM | 3.3 to 4.4x | 9.0x | +31 to 33% | 0 to +1% |
| Dev container in it | 3.3 to 4.0x | 8.9x | +29 to 33% | -1 to +1% |

- **No VM keeps out what the PC itself does.** Windows 11 schedules a VM's CPUs like any program, and ignores the VM's weight and reserve.
- **A dev container adds no noise to a VM,** quiet or not: `fib(30)` took 28.7 ms in it and 28.6 without.
- **Two things do hold in bursts.** 83 instruction counts of one program were all the same. The same program against itself, in alternating runs,
  came out within 0.5% by the median, and up to 8% apart by the mean.
- **VirtualBox on Windows is no choice while Hyper-V is on:** `fib(30)` took 54.8 ms, with three times the spread. Docker Desktop needs Hyper-V on.
- Not measured: VirtualBox on macOS and on Linux.
