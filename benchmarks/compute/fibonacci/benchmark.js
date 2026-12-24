// fib(30), which is 1.3 million calls
function fib(n) {
  return n < 2 ? n : fib(n - 1) + fib(n - 2);
}

function work() {
  return String(fib(30));
}

console.log(work());
