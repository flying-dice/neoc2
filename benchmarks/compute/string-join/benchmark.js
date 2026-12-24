// join a list of 1,000 strings into one, 2,000 times
const words = [];
for (let i = 1; i <= 1000; i++) words.push("w" + i);

let text;
for (let round = 0; round < 2000; round++) text = words.join(",");
console.log(text.length);
