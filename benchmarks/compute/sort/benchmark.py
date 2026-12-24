# sort 100,000 numbers with a comparison of its own
from functools import cmp_to_key


def make_items():
    items, seed = [], 1
    for _ in range(100000):
        seed = (seed * 16807) % 2147483647
        items.append(seed)
    return items


ITEMS = make_items()


def work():
    ordered = sorted(ITEMS, key=cmp_to_key(lambda a, b: b - a))
    total = sum(item * (i % 10) for i, item in enumerate(ordered))
    return f"{ordered[0]} {ordered[-1]} {total}"


print(work())
