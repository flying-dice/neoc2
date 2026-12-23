def work
  x = 0.5
  sum = 0.0
  i = 0
  while i < 5_000_000
    x = 3.75 * x * (1.0 - x)
    sum += x / (1.0 + x)
    i += 1
  end
  format("%.9f %.9f", sum, x)
end
