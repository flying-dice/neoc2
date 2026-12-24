# create 500,000 objects, of which 10,000 at a time are in use
class Point:
    __slots__ = ("x", "y")

    def __init__(self, x, y):
        self.x = x
        self.y = y


def main():
    used = [None] * 10000
    for turn in range(1, 51):
        for i in range(10000):
            used[i] = Point(turn, turn)
    print(used[9999].y)


main()
