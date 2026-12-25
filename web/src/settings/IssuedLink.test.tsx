import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import { withUnit } from '../format';
import { IssuedLink } from './IssuedLink';

vi.unmock('../noBreak');

it('gives another application a message without the characters that keep lines together', async () => {
  const share = vi.fn();
  vi.stubGlobal('navigator', Object.assign(Object.create(navigator), { share }));
  const message = `リンクは${withUnit(7, '日以内')}に使えます。`;
  render(
    <IssuedLink label="招待リンク" path="/invitation" token="x" message={message}>
      {null}
    </IssuedLink>,
  );
  await userEvent.click(screen.getByRole('button', { name: /ほかのアプリで送る/ }));
  expect(share.mock.lastCall?.[0].text).toBe('リンクは7日以内に使えます。');
  vi.unstubAllGlobals();
});
