
times = []
results = []
@REPEATS@.times do
  start = Process.clock_gettime(Process::CLOCK_MONOTONIC, :nanosecond)
  results << work
  times << Process.clock_gettime(Process::CLOCK_MONOTONIC, :nanosecond) - start
end
raise "result changed" unless results.uniq.size == 1
puts results.first
later = times.drop(times.size / 2).sort
warn "ns #{(later[(later.size - 1) / 2] + later[later.size / 2]) / 2}"
