# fib(30), which is 1.3 million calls
def fib(n):
    if n < 2:
        return n
    return fib(n - 1) + fib(n - 2)


def work():
    return str(fib(30))


print(work())
