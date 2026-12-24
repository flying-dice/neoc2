# count 1,000 words 3,000 times each, in one table
def main():
    words = ["w" + str(i) for i in range(1000)]

    counts = {}
    for _ in range(3000):
        for word in words:
            counts[word] = counts.get(word, 0) + 1
    print(counts["w7"])


main()
