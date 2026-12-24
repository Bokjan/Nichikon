import { describe, expect, it } from 'vitest';
import openapi from '../../../crates/server/openapi.json';
import examples from '../../../crates/server/tests/passwords.json';
import {
  explainPassword,
  judgePassword,
  LONGEST_PASSWORD,
  PASSWORD_RULES_ATTRIBUTE,
  SHORTEST_PASSWORD,
} from './passwordRule';

describe('the rule is that of the server', () => {
  it.each(Object.entries(examples))('for the examples: %s', (expected, passwords) => {
    for (const password of passwords) {
      const code = judgePassword(password) ?? 'accepted';
      expect(code, JSON.stringify(password)).toBe(expected);
    }
  });

  it('for the length', () => {
    const { PasswordChange, PasswordReset } = openapi.components.schemas;
    for (const { properties } of [PasswordChange, PasswordReset]) {
      expect(properties.new_password.minLength).toBe(SHORTEST_PASSWORD);
      expect(properties.new_password.maxLength).toBe(LONGEST_PASSWORD);
    }
    expect(judgePassword('Ab1'.padEnd(LONGEST_PASSWORD, 'x'))).toBeNull();
    expect(judgePassword('Ab1'.padEnd(LONGEST_PASSWORD + 1, 'x'))).toBe('password_too_long');
  });

  it('for each character', () => {
    const symbols = '!"#$%&\'()*+,-./:;<=>?@[\\]^_`{|}~';
    expect(symbols).toHaveLength(32);
    for (let code = 0; code < 256; code++) {
      const character = String.fromCharCode(code);
      const isAllowed = /[A-Za-z0-9]/.test(character) || symbols.includes(character);
      const expected = isAllowed ? null : 'password_invalid_characters';
      expect(judgePassword(`Abcdefg1${character}`), String(code)).toBe(expected);
    }
    for (const symbol of symbols) expect(judgePassword(`Abcdefg${symbol}`), symbol).toBeNull();
  });
});

it('names what is missing', () => {
  const explain = (password: string) => explainPassword('password_too_simple', password);
  expect(explain('abcdefg1')).toBe('あと 1 種類必要です。大文字か記号を加えてください。');
  expect(explain('ABCDEFG!')).toBe('あと 1 種類必要です。小文字か数字を加えてください。');
  expect(explain('abcdefgh')).toBe(
    'あと 2 種類必要です。大文字・数字・記号のうち 2 種類を加えてください。',
  );
});

it('names a space, which cannot be seen', () => {
  const explain = (password: string) => explainPassword('password_invalid_characters', password);
  for (const password of ['Abcdef1! ', 'Abcdef1!　']) expect(explain(password)).toMatch(/空白/);
  expect(explain('Abcdef1!あ')).toBeNull();
});

it('is fulfilled by whatever a password manager makes', () => {
  // Lower case, upper case and a digit are required, and nothing is allowed besides but a hyphen.
  expect(PASSWORD_RULES_ATTRIBUTE).toBe(
    'minlength: 8; required: lower; required: upper; required: digit; allowed: [-];',
  );
  for (const password of ['aaaaaaB1', 'aaa-aaB1']) expect(judgePassword(password)).toBeNull();
});
