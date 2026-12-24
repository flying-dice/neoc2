// call a method of one object 3 million times
class Counter {
  constructor() {
    this.count = 0;
  }
  add(n) {
    this.count += n;
  }
}

const counter = new Counter();
for (let i = 0; i < 3000000; i++) counter.add(1);
console.log(counter.count);
