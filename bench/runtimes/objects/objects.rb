class Point
  def initialize(x, y)
    @x = x
    @y = y
  end

  def norm = @x * @x + @y * @y
end

def work
  keep = Array.new(10_000)
  total = 0
  i = 0
  while i < 300_000
    point = Point.new(i % 100, i % 7)
    keep[i % 10_000] = point
    total += point.norm
    i += 1
  end
  "#{total} #{keep[-1].norm}"
end
