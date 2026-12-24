// concatenate two strings, 500,000 times
const words = [];
for (let i = 1; i <= 1000; i++) words.push("w" + i);

const joined = [];
for (let left = 0; left < 500; left++) {
  for (let right = 0; right < 1000; right++) joined[right] = words[left] + words[right];
}
console.log(joined[999]);
