import { expect, it } from 'vitest';
import { ApiError } from './errors';
import { messageFor } from './messages';

it('has a general text for what it does not know', () => {
  const general = messageFor(new Error('anything'));
  expect(general).toMatch(/問題が発生しました/);
  expect(messageFor(new ApiError('from_the_future'))).toBe(general);
  // Every object has this one.
  expect(messageFor(new ApiError('constructor'))).toBe(general);
  expect(messageFor(new ApiError('not_found'))).not.toBe(general);
});

it('says how long to wait, rounded up', () => {
  const text = (seconds: number | null) => messageFor(new ApiError('too_many_attempts', seconds));
  expect(text(0)).toContain('1秒後に');
  expect(text(59)).toContain('59秒後に');
  expect(text(60)).toContain('1分後に');
  expect(text(61)).toContain('2分後に');
  expect(text(900)).toContain('15分後に');
  expect(text(null)).toContain('しばらくして');
});

it('says a long wait in hours', () => {
  const text = (seconds: number | null) =>
    messageFor(new ApiError('too_many_postal_codes', seconds));
  expect(text(3600)).toContain('60分後に');
  expect(text(3601)).toContain('2時間後に');
  expect(text(86_400)).toContain('24時間後に');
  expect(text(null)).toContain('しばらくして');
});
