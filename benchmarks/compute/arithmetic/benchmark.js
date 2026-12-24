// 5 million rounds of +, -, * and /
function work() {
  let x = 0.5;
  let sum = 0;
  for (let i = 0; i < 5000000; i++) {
    x = 3.75 * x * (1 - x);
    sum += x / (1 + x);
  }
  return `${sum.toFixed(9)} ${x.toFixed(9)}`;
}

console.log(work());
