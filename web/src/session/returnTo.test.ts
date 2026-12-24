import { afterEach, expect, it } from 'vitest';
import { loginState, returnPath, tidyAddress } from './returnTo';

afterEach(() => window.history.replaceState(null, '', '/'));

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

it('does not keep the secret of a link', () => {
  const location = { pathname: '/password-reset/x', search: '?a=b', hash: '#secret' };
  expect(loginState({ ...location, state: null, key: '' })).toEqual({
    returnTo: '/password-reset/x?a=b',
  });
});

it('makes one slash of several at the beginning', () => {
  const { origin } = window.location;
  for (const [typed, tidy] of [
    ['//password-reset#token', '/password-reset#token'],
    ['///sites/2?a=b', '/sites/2?a=b'],
    ['//evil.example//x', '/evil.example//x'],
    ['/sites//2', '/sites//2'],
    ['/', '/'],
  ]) {
    window.history.replaceState({ key: 'kept' }, '', origin + typed);
    const { length } = window.history;
    tidyAddress();
    expect(window.location.href).toBe(origin + tidy);
    expect(window.history.state).toEqual({ key: 'kept' });
    expect(window.history.length).toBe(length);
  }
});
