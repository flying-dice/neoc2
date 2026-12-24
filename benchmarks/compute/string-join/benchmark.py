# join a list of 1,000 strings into one, 2,000 times
def main():
    words = ["w" + str(i) for i in range(1, 1001)]

    for _ in range(2000):
        text = ",".join(words)
    print(len(text))


main()
