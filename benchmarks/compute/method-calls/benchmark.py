# call a method of one object 3 million times
class Counter:
    __slots__ = ("count",)

    def __init__(self):
        self.count = 0

    def add(self, n):
        self.count += n


def main():
    counter = Counter()
    for _ in range(3_000_000):
        counter.add(1)
    print(counter.count)


main()
