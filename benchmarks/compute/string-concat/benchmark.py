# build 200,000 strings, join them and split them again
def work():
    pieces = [f"item{i}" for i in range(1, 200001)]
    text = ",".join(pieces)
    back = text.split(",")
    total = sum(map(len, back))
    return f"{len(text)} {len(back)} {total}"


print(work())
