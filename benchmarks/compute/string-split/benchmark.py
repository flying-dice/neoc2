# split a text into 1,000 strings, 1,000 times
def main():
    text = ",".join(["w" + str(i) for i in range(1, 1001)])

    for _ in range(1000):
        parts = text.split(",")
    print(len(parts))


main()
