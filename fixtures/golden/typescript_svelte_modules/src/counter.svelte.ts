export function createCounter(step: unknown) {
  let count = $state(0);
  const delta = $derived(step as number);
  return {
    get count() {
      return count;
    },
    increment() {
      count += delta;
    },
  };
}
