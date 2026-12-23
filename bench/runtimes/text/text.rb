def work
  pieces = (1..200_000).map { |i| "item#{i}" }
  text = pieces.join(",")
  back = text.split(",")
  total = back.sum(&:length)
  "#{text.length} #{back.length} #{total}"
end
