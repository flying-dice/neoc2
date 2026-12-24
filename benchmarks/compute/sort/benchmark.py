# sort a copy of 10,000 numbers with a comparison function, 10 times
from functools import cmp_to_key


def main():
    numbers, seed = [], 1
    for _ in range(10000):
        seed = (seed * 16807) % 2147483647
        numbers.append(seed)

    for _ in range(10):
        ordered = sorted(numbers, key=cmp_to_key(lambda a, b: b - a))
    print(ordered[4999])


main()
