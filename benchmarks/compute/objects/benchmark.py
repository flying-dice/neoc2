# create 300,000 objects and call a method of each
class Point:
    __slots__ = ("x", "y")

    def __init__(self, x, y):
        self.x = x
        self.y = y

    def norm(self):
        return self.x * self.x + self.y * self.y


def work():
    keep, total = [None] * 10000, 0
    for i in range(300000):
        point = Point(i % 100, i % 7)
        keep[i % 10000] = point
        total += point.norm()
    return f"{total} {keep[-1].norm()}"


print(work())
