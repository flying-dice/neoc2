def make_words
  seed = 1
  Array.new(500_000) do
    seed = (seed * 171 + 11213) % 53125
    "w#{seed % 5000}"
  end
end

WORDS = make_words

def work
  counts = WORDS.tally
  "#{counts.size} #{counts.values.max} #{counts.fetch("w7", 0)}"
end
