import { expect, it } from 'vitest';
import { sha256, toBase64Url } from './encoding';

it('hashes as everybody does', async () => {
  // `printf abc | sha256sum`
  expect(await sha256('abc')).toBe(
    'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad',
  );
});

it('writes keys as the server does', () => {
  expect(toBase64Url(new Uint8Array([251, 255, 254, 1]).buffer)).toBe('-__-AQ');
});
