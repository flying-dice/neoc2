# concatenate two strings, 500,000 times
def main():
    words = ["w" + str(i) for i in range(1, 1001)]

    joined = [None] * 1000
    for left in range(500):
        for right in range(1000):
            joined[right] = words[left] + words[right]
    print(joined[999])


main()
