import { useSyncExternalStore } from 'react';

/** A tiny observable value for React: `use()` re-renders on every `set`. */
export function createStore<T>(initial: T) {
  let value = initial;
  const listeners = new Set<() => void>();
  const subscribe = (listener: () => void) => {
    listeners.add(listener);
    return () => listeners.delete(listener);
  };
  return {
    get: () => value,
    set(next: T | ((value: T) => T)) {
      value = typeof next === 'function' ? (next as (value: T) => T)(value) : next;
      for (const listener of listeners) listener();
    },
    use: () => useSyncExternalStore(subscribe, () => value),
  };
}
