// 5 million rounds of +, -, * and /
let x = 0.5;
let sum = 0;
for (let i = 0; i < 5000000; i++) {
  x = 3.75 * x * (1 - x);
  sum += x / (1 + x);
}
console.log(Math.floor(sum));
