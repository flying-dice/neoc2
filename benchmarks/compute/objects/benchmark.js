// create 300,000 objects and call a method of each
class Point {
  constructor(x, y) {
    this.x = x;
    this.y = y;
  }
  norm() {
    return this.x * this.x + this.y * this.y;
  }
}

function work() {
  const keep = new Array(10000);
  let total = 0;
  for (let i = 0; i < 300000; i++) {
    const point = new Point(i % 100, i % 7);
    keep[i % 10000] = point;
    total += point.norm();
  }
  return `${total} ${keep[9999].norm()}`;
}

console.log(work());
