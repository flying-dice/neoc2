// count 1,000 words 3,000 times each, in one table
const words = [];
for (let i = 1; i <= 1000; i++) words.push("w" + i);

const counts = new Map();
for (let round = 0; round < 3000; round++) {
  for (const word of words) counts.set(word, (counts.get(word) ?? 0) + 1);
}
console.log(counts.get("w7"));
