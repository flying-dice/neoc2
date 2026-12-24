# 5 million rounds of +, -, * and /
def work():
    x, total = 0.5, 0.0
    for _ in range(5_000_000):
        x = 3.75 * x * (1.0 - x)
        total += x / (1.0 + x)
    return f"{total:.9f} {x:.9f}"


print(work())
