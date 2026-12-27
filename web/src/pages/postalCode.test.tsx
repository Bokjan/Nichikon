import { act, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, expect, it } from 'vitest';
import { heading, openApp } from '../test/app';
import { FakeServer, failure, later } from '../test/server';

const PATH = '/sites/1/settings/postal-code';
const GET = `GET /api/v1/sites/1/postal-code`;
const PUT = `PUT /api/v1/sites/1/postal-code`;
const DELETE = `DELETE /api/v1/sites/1/postal-code`;

let server: FakeServer;

beforeEach(() => {
  server = new FakeServer();
  server.user = 'alice';
});

const main = () => within(screen.getByRole('main'));
const text = () => screen.getByRole('main').textContent ?? '';
const field = () => main().findByRole<HTMLInputElement>('textbox', { name: '郵便番号' });
const button = (name: string) => main().queryByRole<HTMLButtonElement>('button', { name });

async function open(code?: string) {
  if (code) server.postalCodes.set(1, code);
  const app = openApp(PATH);
  await heading('郵便番号');
  await field();
  return app;
}

it('can be seen in the settings, and leads to its page', async () => {
  const { user, path } = openApp('/sites/1/settings');
  const row = await screen.findByRole('link', { name: '郵便番号 未登録' });
  await user.click(row);
  await heading('郵便番号');
  expect(path()).toBe(PATH);
});

it('says what it is for, and who gets to know what', async () => {
  await open();
  expect(text()).toMatch(/「風景」.*天気.*日の出・日の入り/);
  expect(text()).toMatch(/共有している相手.*郵便番号は表示されません/);
  expect(text()).toMatch(/Open-Meteoに送るのは、おおよその場所だけです。郵便番号は送りません/);
  expect(text()).toContain('日中の発電の状況から雲の量を推測します');
});

it('is sent as 7 digits, however it was typed, and never as part of an address', async () => {
  const { user, entry } = await open();
  expect(button('郵便番号を削除')).toBeNull();
  await user.type(await field(), '〒１００－０００１{Enter}');
  await waitFor(() => expect(text()).toContain('郵便番号100-0001を登録しました。'));
  expect(server.changes).toEqual([
    { name: 'PUT /api/v1/sites/1/postal-code', body: { postal_code: '1000001' } },
  ]);
  // What has been done has the focus, and the form shows what is stored now.
  expect(document.activeElement?.textContent).toContain('登録しました');
  expect((await field()).value).toBe('100-0001');
  expect(entry() + server.requests.join() + JSON.stringify(localStorage)).not.toMatch(/100-?0001/);
});

it('can be changed and removed', async () => {
  const { user } = await open('1000001');
  expect((await field()).value).toBe('100-0001');
  await user.clear(await field());
  await user.type(await field(), '5300001');
  await user.click(button('郵便番号を変更') as HTMLElement);
  await waitFor(() => expect(text()).toContain('郵便番号を530-0001に変更しました。'));
  expect(server.postalCodes.get(1)).toBe('5300001');
  await user.click(button('郵便番号を削除') as HTMLElement);
  await waitFor(() => expect(text()).toContain('郵便番号を削除しました。'));
  expect(server.postalCodes.size).toBe(0);
  expect((await field()).value).toBe('');
  expect(button('郵便番号を登録')).not.toBeNull();
  expect(button('郵便番号を削除')).toBeNull();
});

it('is not sent if it cannot be one', async () => {
  const { user } = await open();
  await user.type(await field(), '100-000{Enter}');
  expect(main().getByRole('alert').textContent).toBe('郵便番号は、数字7桁で入力してください。');
  expect((await field()).getAttribute('aria-invalid')).toBe('true');
  expect(document.activeElement).toBe(await field());
  expect(server.changes).toEqual([]);
});

it.each([
  ['invalid_postal_code', 400, '数字7桁で', 'true'],
  ['unknown_postal_code', 400, '場所が見つかりません', 'true'],
  ['too_many_postal_codes', 429, '2時間後にお試しください', 'false'],
] as const)(
  'says what is wrong at %s, and keeps what was typed',
  async (code, status, says, bad) => {
    const { user } = await open('1000001');
    server.overrides.set(PUT, () => failure(status, code, { 'Retry-After': '7000' }));
    await user.clear(await field());
    await user.type(await field(), '9999999{Enter}');
    await waitFor(() => expect(text()).toContain(says));
    expect((await field()).value).toBe('9999999');
    expect((await field()).getAttribute('aria-invalid')).toBe(bad);
  },
);

it('says so if it could not be removed, and does it only once', async () => {
  const { user } = await open('1000001');
  const answer = later();
  server.overrides.set(DELETE, answer.wait);
  await user.click(button('郵便番号を削除') as HTMLElement);
  expect(button('削除しています…')?.disabled).toBe(true);
  await user.click(button('削除しています…') as HTMLElement);
  await act(async () => answer.answer(failure(503, 'unavailable')));
  await waitFor(() => expect(text()).toContain('サーバーが混み合っています'));
  expect(server.count(DELETE)).toBe(1);
  expect((await field()).value).toBe('100-0001');
  // It is about something that is over once a change has worked.
  await user.clear(await field());
  await user.type(await field(), '5300001{Enter}');
  await waitFor(() => expect(text()).toContain('郵便番号を530-0001に変更しました。'));
  expect(text()).not.toContain('サーバーが混み合っています');
});

it('shows what is stored if the answer to a change was lost', async () => {
  const { user } = await open();
  server.overrides.set(PUT, () => {
    server.postalCodes.set(1, '1000001');
    return Promise.reject(new TypeError('no network'));
  });
  await user.type(await field(), '1000001{Enter}');
  await waitFor(() => expect(button('郵便番号を削除')).not.toBeNull());
  expect((await field()).value).toBe('100-0001');
});

it('does not say that there is none if that is not known', async () => {
  server.overrides.set(GET, () => failure(500, 'internal'));
  openApp(PATH);
  await screen.findByText(/郵便番号の登録状況を確認できません/);
  expect(main().queryByRole('textbox')).toBeNull();
});
