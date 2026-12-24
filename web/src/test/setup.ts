import { cleanup } from '@testing-library/react';
import { afterEach, beforeEach, vi } from 'vitest';
import { FakeEventSource } from './eventSource';
import { setVisibility } from './page';

// The tests are about the words, so they are written with ordinary spaces and dates. That the real ones keep
// lines together is tested in noBreak.test.ts, and that they are used in text.test.ts.
vi.mock('../noBreak', () => ({ SPACE: ' ', JOINER: '' }));

beforeEach(() => {
  FakeEventSource.all = [];
  vi.stubGlobal('EventSource', FakeEventSource);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  setVisibility('visible');
  localStorage.clear();
});

// jsdom has the element, but not what makes it a dialog.
HTMLDialogElement.prototype.showModal = function () {
  this.open = true;
};
HTMLDialogElement.prototype.close = function () {
  if (!this.open) return;
  this.open = false;
  this.dispatchEvent(new Event('close'));
};

// Nothing has a size there, so nothing changes it either.
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
