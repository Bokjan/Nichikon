import { expect, it } from 'vitest';
import openapi from '../../../crates/server/openapi.json';
import { ApiError } from './errors';
import { messageFor, SHORTEST_PASSWORD } from './messages';

it('has a general text for what it does not know', () => {
  const general = messageFor(new Error('anything'));
  expect(general).toMatch(/問題が起きました/);
  expect(messageFor(new ApiError('from_the_future'))).toBe(general);
  // Every object has this one.
  expect(messageFor(new ApiError('constructor'))).toBe(general);
  expect(messageFor(new ApiError('not_found'))).not.toBe(general);
});

it('says how long to wait, rounded up', () => {
  const text = (seconds: number | null) => messageFor(new ApiError('too_many_attempts', seconds));
  expect(text(0)).toContain('1 秒後に');
  expect(text(59)).toContain('59 秒後に');
  expect(text(60)).toContain('1 分後に');
  expect(text(61)).toContain('2 分後に');
  expect(text(900)).toContain('15 分後に');
  expect(text(null)).toContain('しばらく待って');
});

it('has the same rule for new passwords as the server', () => {
  const { PasswordChange, PasswordReset } = openapi.components.schemas;
  for (const { properties } of [PasswordChange, PasswordReset]) {
    expect(properties.new_password.minLength).toBe(SHORTEST_PASSWORD);
  }
});
