import { expect, it } from 'vitest';
import { returnPath } from './returnTo';

it('keeps addresses of this program', () => {
  for (const returnTo of ['/', '/sites/2', '/sites/2?day=2026-12-24#now']) {
    expect(returnPath({ returnTo })).toBe(returnTo);
  }
});

it('leads nowhere else', () => {
  for (const returnTo of [
    'https://evil.example/',
    '//evil.example/',
    '/\\evil.example/',
    '\\\\evil.example/',
    '/\t/evil.example/',
    '/.//evil.example/',
    '/a/..//evil.example/',
    'javascript:alert(1)',
    'sites/1',
    '//',
    '',
    5,
    null,
  ]) {
    expect(returnPath({ returnTo }), String(returnTo)).toBe('/');
  }
  for (const state of [null, undefined, 'text', {}]) expect(returnPath(state)).toBe('/');
});
