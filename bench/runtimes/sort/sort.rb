def make_items
  seed = 1
  Array.new(100_000) { seed = (seed * 16807) % 2147483647 }
end

ITEMS = make_items

def work
  sorted = ITEMS.sort { |a, b| b <=> a }
  sum = sorted.each_with_index.sum { |item, i| item * (i % 10) }
  "#{sorted.first} #{sorted.last} #{sum}"
end
