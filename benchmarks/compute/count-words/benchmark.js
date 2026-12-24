// make 500,000 words and count them in a table
const words = [];
for (let i = 0, seed = 1; i < 500000; i++) {
  seed = (seed * 171 + 11213) % 53125;
  words.push(`w${seed % 5000}`);
}

function work() {
  const counts = new Map();
  for (const word of words) counts.set(word, (counts.get(word) ?? 0) + 1);
  let most = 0;
  for (const count of counts.values()) most = Math.max(most, count);
  return `${counts.size} ${most} ${counts.get("w7") ?? 0}`;
}

console.log(work());
