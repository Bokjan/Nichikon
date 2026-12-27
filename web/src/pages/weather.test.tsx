import { act, cleanup, render, screen, within } from '@testing-library/react';
import { MemoryRouter, useNavigate } from 'react-router';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from '../App';
import type { Weather } from '../api/client';
import { PICTURES } from '../present/pictures';
import { SessionStore } from '../session/store';
import { FakeEventSource, reading, STATE } from '../test/eventSource';
import { setVisibility } from '../test/page';
import { FakeServer, failure, json, later, weatherOf } from '../test/server';

/*
 * When 「現在」 asks for the weather, and what it does with the answer. What the picture looks like with it is tested in
 * present/pictures.test.tsx.
 */

const ASK = 'GET /api/v1/sites/1/weather';
const MINUTE = 60_000;
const RAIN: Weather = weatherOf({
  ...{ source: 'forecast', cloud_cover_percent: 100, precipitation: 'rain', intensity: 'light' },
  position: { latitude: 35, longitude: 137 },
});

let server: FakeServer;
let navigate: ReturnType<typeof useNavigate>;

beforeEach(async () => {
  // Loading it takes real time, for which the tests do not wait.
  for (const { code } of PICTURES) code.load();
  await vi.waitFor(() => expect(PICTURES.every(({ code }) => code.read().Show)).toBe(true));
  vi.useFakeTimers({ now: Date.parse('2026-12-24T03:00:20Z') });
  vi.stubGlobal('matchMedia', () => ({
    matches: false,
    addEventListener: () => {},
    removeEventListener: () => {},
  }));
  localStorage.setItem('nichikon.picture', 'scene');
  server = new FakeServer();
  server.user = 'alice';
  server.weather = RAIN;
});

async function settle() {
  for (let i = 0; i < 10; i++) await act(() => vi.advanceTimersByTimeAsync(1));
}

const send = () =>
  act(() => {
    if (document.visibilityState === 'hidden') return;
    FakeEventSource.last.send('state', STATE);
    FakeEventSource.last.send('reading', reading({ ts: new Date().toISOString() }));
  });

/** Lets time pass, with a reading now and then. */
async function pass(minutes: number) {
  for (let i = 0; i < minutes * 6; i++) {
    await act(() => vi.advanceTimersByTimeAsync(MINUTE / 6));
    send();
  }
  await settle();
}

function Navigation() {
  navigate = useNavigate();
  return null;
}

async function open(path = '/sites/1') {
  render(
    <MemoryRouter initialEntries={[path]}>
      <App store={new SessionStore()} />
      <Navigation />
    </MemoryRouter>,
  );
  await settle();
}

async function openConnected() {
  await open();
  send();
  await settle();
}

const card = () => screen.getByRole('region', { name: '電力の流れ' });
const isRaining = () => card().querySelector('[data-what="rain"] [data-layer]') !== null;
const credit = () => within(card()).queryByRole('link', { name: '天気：Open-Meteo' });

it('shows the picture first and asks then', async () => {
  const answer = later();
  server.overrides.set(ASK, answer.wait);
  await open();
  expect(card().querySelector('[class*=_scenery_]')).not.toBeNull();
  expect(server.count(ASK)).toBe(0);
  send();
  await settle();
  expect(server.count(ASK)).toBe(1);
  expect(card().textContent).toContain('3.21');
  expect(isRaining()).toBe(false);
  answer.answer(json(RAIN));
  await settle();
  expect(isRaining()).toBe(true);
  expect(credit()).not.toBeNull();
});

it.each(['standard', 'merged'])('never asks for the picture %s', async (picture) => {
  localStorage.setItem('nichikon.picture', picture);
  await openConnected();
  await pass(20);
  expect(server.count(ASK)).toBe(0);
});

it('asks as soon as the picture is chosen', async () => {
  localStorage.setItem('nichikon.picture', 'standard');
  await openConnected();
  localStorage.setItem('nichikon.picture', 'scene');
  act(() => void window.dispatchEvent(new StorageEvent('storage')));
  await settle();
  expect(server.count(ASK)).toBe(1);
});

it('asks again after a quarter of an hour', async () => {
  await openConnected();
  await pass(13);
  expect(server.count(ASK)).toBe(1);
  await pass(3);
  expect(server.count(ASK)).toBe(2);
  await pass(15);
  expect(server.count(ASK)).toBe(3);
});

describe('asks again after a minute', () => {
  it('if there should be a forecast', async () => {
    server.weather = { ...weatherOf({ position: RAIN.position }) };
    await openConnected();
    await pass(2);
    expect(server.count(ASK)).toBe(2);
    server.weather = RAIN;
    await pass(1);
    expect(isRaining()).toBe(true);
    await pass(10);
    expect(server.count(ASK)).toBe(3);
  });

  it('but not without a postal code, for which there is none', async () => {
    server.weather = weatherOf({ source: 'generation', cloud_cover_percent: 95 });
    await openConnected();
    await pass(13);
    expect(server.count(ASK)).toBe(1);
    expect(card().querySelector('[class*=_cloud_][data-grey]')).not.toBeNull();
    expect(credit()).toBeNull();
  });

  it('after an error, about which nothing is said', async () => {
    server.overrides.set(ASK, () => failure(503, 'unavailable'));
    await openConnected();
    const words = () => screen.getByRole('main').textContent;
    expect(isRaining()).toBe(false);
    expect(words()).not.toMatch(/Open-Meteo|サーバー|問題が/);
    expect(server.count(ASK)).toBe(1);
    await pass(2);
    expect(server.count(ASK)).toBe(3);
    server.overrides.clear();
    await pass(1);
    expect(isRaining()).toBe(true);
  });
});

it('does not use an answer any more after half an hour, but still where the home is', async () => {
  // So far in the west that the sun is elsewhere than in the middle of Japan.
  server.weather = { ...RAIN, position: { latitude: 26, longitude: 127 } };
  const sun = () => card().querySelector('[class*=_sun_]')?.getAttribute('cx');
  await openConnected();
  server.overrides.set(ASK, () => failure(500, 'internal'));
  await pass(28);
  expect(isRaining()).toBe(true);
  await pass(3);
  expect(isRaining()).toBe(false);
  expect(credit()).toBeNull();
  const there = sun();
  // Of the same minute in the middle of Japan.
  cleanup();
  server.weather = weatherOf();
  server.overrides.clear();
  await openConnected();
  expect(Number(there) - Number(sun())).toBeGreaterThan(5);
});

it('asks nothing while the values are old', async () => {
  await openConnected();
  // The server is there, but has nothing new of the home.
  for (let i = 0; i < 20 * 6; i++) {
    await act(() => vi.advanceTimersByTimeAsync(MINUTE / 6));
    act(() => FakeEventSource.last.send('ping'));
  }
  await settle();
  expect(server.count(ASK)).toBe(1);
  send();
  await settle();
  expect(server.count(ASK)).toBe(2);
});

it('is there at once when somebody comes back from another screen', async () => {
  await openConnected();
  await act(async () => void navigate('/sites/1/history'));
  await pass(8);
  await act(async () => void navigate('/sites/1'));
  await settle();
  send();
  await settle();
  expect(server.count(ASK)).toBe(1);
  expect(isRaining()).toBe(true);
  expect(card().querySelectorAll('[class*=_fading_]:not([data-first])').length).toBe(0);
});

it('asks nothing while nobody looks, and then at once', async () => {
  await openConnected();
  act(() => setVisibility('hidden'));
  await pass(50);
  expect(server.count(ASK)).toBe(1);
  const answer = later();
  server.overrides.set(ASK, answer.wait);
  act(() => setVisibility('visible'));
  await settle();
  send();
  await settle();
  expect(server.count(ASK)).toBe(2);
  // The old answer has not come back in the meantime.
  expect(isRaining()).toBe(false);
});

it('does not ask again when somebody looks again soon', async () => {
  await openConnected();
  act(() => setVisibility('hidden'));
  await pass(2);
  act(() => setVisibility('visible'));
  await settle();
  send();
  await settle();
  expect(server.count(ASK)).toBe(1);
  expect(isRaining()).toBe(true);
});

it.each([
  ['was changed', undefined],
  // It may have been changed all the same.
  ['may have been changed', () => failure(500, 'internal')],
])(
  'asks at once after the postal code %s, and shows nothing of the other place',
  async (_, fail) => {
    await openConnected();
    if (fail) server.overrides.set('PUT /api/v1/sites/1/postal-code', fail);
    await act(async () => void navigate('/sites/1/settings/postal-code'));
    await settle();
    const field = screen.getByRole<HTMLInputElement>('textbox', { name: '郵便番号' });
    field.value = '100-0001';
    await act(async () => field.form?.requestSubmit());
    await settle();
    expect(server.postalCodes.get(1)).toBe(fail ? undefined : '1000001');
    const answer = later();
    server.overrides.set(ASK, answer.wait);
    await act(async () => void navigate('/sites/1'));
    await settle();
    send();
    await settle();
    expect(server.count(ASK)).toBe(2);
    expect(isRaining()).toBe(false);
  },
);
