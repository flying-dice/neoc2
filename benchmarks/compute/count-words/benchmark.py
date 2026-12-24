# make 500,000 words and count them in a table
from collections import Counter


def make_words():
    words, seed = [], 1
    for _ in range(500000):
        seed = (seed * 171 + 11213) % 53125
        words.append(f"w{seed % 5000}")
    return words


WORDS = make_words()


def work():
    counts = Counter(WORDS)
    return f"{len(counts)} {max(counts.values())} {counts['w7']}"


print(work())
