# 5 million rounds of +, -, * and /
def main():
    x, total = 0.5, 0.0
    for _ in range(5_000_000):
        x = 3.75 * x * (1 - x)
        total += x / (1 + x)
    print(int(total))


main()
