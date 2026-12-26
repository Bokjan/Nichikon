import { act } from '@testing-library/react';

const watched = new Set<IntersectionObserverCallback>();

/** jsdom does not know where anything is. As long as no test says so, nothing is near. */
export class FakeIntersectionObserver {
  static forget(): void {
    watched.clear();
  }

  readonly #tell: IntersectionObserverCallback;
  constructor(tell: IntersectionObserverCallback) {
    this.#tell = tell;
  }
  observe() {
    watched.add(this.#tell);
  }
  disconnect() {
    watched.delete(this.#tell);
  }
}

/** Somebody scrolls to everything that waits for that, or away from it. */
export function come(isIntersecting: boolean): void {
  act(() => {
    for (const tell of [...watched]) {
      tell([{ isIntersecting } as IntersectionObserverEntry], {} as IntersectionObserver);
    }
  });
}
