import { expect, it } from 'vitest';
import { formatPostalCode, readPostalCode } from './postalCodeText';

it.each([
  '1000001',
  '100-0001',
  ' 100-0001 ',
  '〒100-0001',
  '〒 1000001',
  '１００－０００１',
  '〒１００−０００１　',
  '100ー0001',
  '100ｰ0001',
  '100‐0001',
  '100–0001',
  '100 0001',
  '100 - 0001',
])('reads %s', (typed) => {
  expect(readPostalCode(typed)).toBe('1000001');
});

it.each(['', '〒', '100', '100-000', '10000011', '1000-001', '100--0001', '100-000a', 'T1000001'])(
  'does not take %s for one',
  (typed) => {
    expect(readPostalCode(typed)).toBeNull();
  },
);

it('writes it as on a letter', () => {
  expect(formatPostalCode('0600001')).toBe('060-0001');
});
