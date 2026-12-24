// create 500,000 objects, of which 10,000 at a time are in use
class Point {
  constructor(x, y) {
    this.x = x;
    this.y = y;
  }
}

const used = [];
for (let round = 1; round <= 50; round++) {
  for (let i = 0; i < 10000; i++) used[i] = new Point(round, round);
}
console.log(used[9999].y);
