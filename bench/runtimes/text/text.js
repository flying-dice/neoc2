function work() {
  const pieces = [];
  for (let i = 1; i <= 200000; i++) pieces.push(`item${i}`);
  const text = pieces.join(",");
  const back = text.split(",");
  let total = 0;
  for (const piece of back) total += piece.length;
  return `${text.length} ${back.length} ${total}`;
}
