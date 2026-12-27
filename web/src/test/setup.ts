import { cleanup } from '@testing-library/react';
import { afterEach, beforeEach, expect, vi } from 'vitest';
import { FakeEventSource } from './eventSource';
import { FakeIntersectionObserver } from './near';
import { setVisibility } from './page';
import { unknown } from './unknown';

// The tests are about the words, so they are written with ordinary spaces and dates. That the real ones keep
// lines together is tested in noBreak.test.ts, and that they are used in text.test.ts.
vi.mock('../noBreak', () => ({ SPACE: ' ', JOINER: '' }));

beforeEach(() => {
  FakeEventSource.all = [];
  vi.stubGlobal('EventSource', FakeEventSource);
  FakeIntersectionObserver.forget();
  vi.stubGlobal('IntersectionObserver', FakeIntersectionObserver);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  setVisibility('visible');
  localStorage.clear();
  // Last, since it can throw: without the rest, the next tests would fail for no reason of their own.
  expect(unknown.splice(0), 'asked of the made-up server without an answer').toEqual([]);
});

// jsdom has the element, but not what makes it a dialog. The focus returns to where it was.
const openers = new WeakMap<HTMLDialogElement, Element | null>();
HTMLDialogElement.prototype.showModal = function () {
  openers.set(this, document.activeElement);
  this.open = true;
  this.querySelector<HTMLElement>('button, input, [tabindex="0"]')?.focus();
};
HTMLDialogElement.prototype.close = function () {
  if (!this.open) return;
  this.open = false;
  const opener = openers.get(this);
  if (opener instanceof HTMLElement) opener.focus();
  this.dispatchEvent(new Event('close'));
};

// Nothing has a size there, so nothing changes it either.
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
