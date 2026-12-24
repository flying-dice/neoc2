// sort a copy of 10,000 numbers with a comparison function, 10 times
const numbers = [];
for (let i = 0, seed = 1; i < 10000; i++) {
  seed = (seed * 16807) % 2147483647;
  numbers.push(seed);
}

let sorted;
for (let round = 0; round < 10; round++) sorted = numbers.toSorted((a, b) => b - a);
console.log(sorted[4999]);
