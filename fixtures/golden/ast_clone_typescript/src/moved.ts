function first(request) {
  let score = 0;
  for (const item of request.items) {
    if (item.weight > 2) {
      score += item.weight;
    }
  }
  return score;
}

function second(request) {
  const base = 1;
  let score = base;
  for (const item of request.items) {
    if (item.weight > 2) {
      score += item.weight;
    }
  }
  return score;
}
