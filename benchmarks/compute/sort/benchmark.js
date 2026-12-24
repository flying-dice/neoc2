// sort 100,000 numbers with a comparison of its own
const items = [];
for (let i = 0, seed = 1; i < 100000; i++) {
  seed = (seed * 16807) % 2147483647;
  items.push(seed);
}

function work() {
  const sorted = items.toSorted((a, b) => b - a);
  let sum = 0;
  sorted.forEach((item, i) => (sum += item * (i % 10)));
  return `${sorted[0]} ${sorted.at(-1)} ${sum}`;
}

console.log(work());
