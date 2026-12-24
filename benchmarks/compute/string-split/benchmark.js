// split a text into 1,000 strings, 1,000 times
const words = [];
for (let i = 1; i <= 1000; i++) words.push("w" + i);
const text = words.join(",");

let parts;
for (let round = 0; round < 1000; round++) parts = text.split(",");
console.log(parts.length);
