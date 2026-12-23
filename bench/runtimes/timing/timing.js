
const times = [];
let result;
for (let r = 0; r < @REPEATS@; r++) {
  const begin = performance.now();
  const value = work();
  times.push(performance.now() - begin);
  if (result !== undefined && result !== value) throw new Error("result changed");
  result = value;
}
console.log(result);
const later = times.slice(times.length >> 1).sort((a, b) => a - b);
const middle = (later[(later.length - 1) >> 1] + later[later.length >> 1]) / 2;
console.error("ns", Math.round(middle * 1e6));
