import { beforeEach, describe, expect, it, vi } from 'vitest';
import { APP_NAME } from '../name';
import type { Order, Question } from './messages';
import { addNotifications, NAME } from './push';

const ORIGIN = 'https://battery.example';
const NOTICES = `${ORIGIN}/sites/1/notices`;

type Options = NotificationOptions & { renotify: boolean };

/** A window of the browser, and what the page in it says to the question of the worker. */
class FakeWindow {
  readonly url: string;
  readonly visibilityState: DocumentVisibilityState;
  readonly focus = vi.fn(async () => this);
  readonly navigate = vi.fn();
  readonly heard: (Question | Order)[] = [];
  readonly #answer: boolean | null;

  constructor(path: string, answer: boolean | null, visibilityState: DocumentVisibilityState) {
    this.url = ORIGIN + path;
    this.visibilityState = visibilityState;
    this.#answer = answer;
  }

  postMessage(message: Question | Order, ports: MessagePort[] = []) {
    this.heard.push(message);
    if (this.#answer !== null) ports[0]?.postMessage(this.#answer);
  }

  get orders() {
    return this.heard.filter(({ kind }) => kind === 'open');
  }
}

let windows: FakeWindow[];
const listeners = new Map<string, (event: never) => void>();
const show = vi.fn(async (_title: string, _options: Options) => {});
const openWindow = vi.fn(async (_address: string) => null);
const matchAll = vi.fn(async (_options: ClientQueryOptions) => windows);

beforeEach(() => {
  windows = [];
  for (const mock of [show, openWindow, matchAll]) mock.mockClear();
  const scope = {
    location: new URL(ORIGIN),
    registration: { showNotification: show },
    clients: { matchAll, openWindow },
    addEventListener: (name: string, listener: (event: never) => void) =>
      listeners.set(name, listener),
  };
  addNotifications(scope as unknown as ServiceWorkerGlobalScope);
});

async function fire(name: string, event: object) {
  let done: Promise<unknown> | null = null;
  const waitUntil = (work: Promise<unknown>) => (done = work);
  listeners.get(name)?.({ ...event, waitUntil } as never);
  // Otherwise the browser may stop the worker before it is done.
  expect(done).not.toBeNull();
  await done;
}

/** What a browser does with the text of a message. */
async function push(text: string | null): Promise<[string, Options]> {
  await fire('push', { data: text === null ? null : { json: () => JSON.parse(text) } });
  expect(show).toHaveBeenCalledTimes(1);
  return show.mock.calls[0] as [string, Options];
}

async function press(address: unknown) {
  const close = vi.fn();
  await fire('notificationclick', { notification: { data: address, close } });
  expect(close).toHaveBeenCalled();
}

const add = (
  path: string,
  answer: boolean | null,
  visibility: DocumentVisibilityState = 'hidden',
) => {
  const window = new FakeWindow(path, answer, visibility);
  windows.push(window);
  return window;
};

describe('a message', () => {
  const MESSAGE = {
    web_push: 8030,
    notification: {
      ...{ title: '機器に異常が発生しました（コード101）', body: '「自宅」：12月27日（日） 15:02' },
      ...{ navigate: NOTICES, tag: '1-fault', lang: 'ja' },
    },
  };

  it('is shown as the server has written it, with a sound also if it replaces another', async () => {
    const [title, options] = await push(JSON.stringify(MESSAGE));
    expect(title).toBe('機器に異常が発生しました（コード101）');
    expect(options).toMatchObject({
      ...{ body: '「自宅」：12月27日（日） 15:02', tag: '1-fault', lang: 'ja' },
      ...{ data: NOTICES, renotify: true },
    });
  });

  it.each([
    ['nothing', null],
    ['no JSON', '自宅'],
    ['null', 'null'],
    ['a number', '8030'],
    ['another form', '{"web_push":8030}'],
    ['a notification that is none', '{"notification":"自宅"}'],
    ['no title', '{"notification":{"body":"自宅"}}'],
    ['an empty title', '{"notification":{"title":""}}'],
    ['a title that is no text', '{"notification":{"title":{}}}'],
  ])('shows something in any case: %s', async (_, text) => {
    const [title, options] = await push(text);
    expect(title).toBe('ひだまり');
    expect(options.body).toContain('表示できませんでした');
    // Without one, `renotify` is an error and nothing would be shown.
    expect(options.tag).toBeTruthy();
    expect(options.data).toBe(`${ORIGIN}/`);
  });

  it('needs no more than a title', async () => {
    const text = JSON.stringify({ notification: { title: 'a', body: 1, tag: '', navigate: null } });
    const [title, options] = await push(text);
    expect([title, options.body, options.data]).toEqual(['a', '', `${ORIGIN}/`]);
    expect(options.tag).toBeTruthy();
  });

  it('has the name that the pages have', () => {
    expect(NAME).toBe(APP_NAME);
  });
});

describe('a press', () => {
  it('opens a window if there is none', async () => {
    await press(NOTICES);
    expect(openWindow.mock.calls).toEqual([[NOTICES]]);
    // Also those that a new worker does not control yet.
    expect(matchAll).toHaveBeenCalledWith({ type: 'window', includeUncontrolled: true });
  });

  it.each([
    'https://evil.example/sites/1',
    '//evil.example/',
    'javascript:alert(1)',
    'https://battery.example.evil.example/',
    'http://battery.example/',
    '',
    undefined,
    { href: NOTICES },
  ])('never leads away from this server: %s', async (address) => {
    await press(address);
    expect(openWindow.mock.calls).toEqual([[`${ORIGIN}/`]]);
  });

  it('uses a window that agrees, without loading it anew', async () => {
    const window = add('/sites/1', true);
    await press(`${NOTICES}?a=1`);
    expect(window.orders).toEqual([{ kind: 'open', path: '/sites/1/notices?a=1' }]);
    expect(window.focus).toHaveBeenCalledTimes(1);
    expect(window.navigate).not.toHaveBeenCalled();
    expect(openWindow).not.toHaveBeenCalled();
  });

  it('leaves a window alone in which something could be lost', async () => {
    const window = add('/account/password', false, 'visible');
    await press(NOTICES);
    expect(window.orders).toEqual([]);
    expect(window.focus).not.toHaveBeenCalled();
    expect(openWindow).toHaveBeenCalledTimes(1);
  });

  it('chooses the one that shows the page already, then one that can be seen', async () => {
    const [hidden, visible] = [add('/', true), add('/sites/2', true, 'visible')];
    await press(NOTICES);
    expect([hidden.orders.length, visible.orders.length]).toEqual([0, 1]);
    const same = add('/sites/1/notices', true);
    await press(NOTICES);
    expect([hidden.orders.length, visible.orders.length, same.orders.length]).toEqual([0, 1, 1]);
    expect(openWindow).not.toHaveBeenCalled();
  });

  it('goes on to the next window if one refuses', async () => {
    const [typing, other] = [add('/account/password', false, 'visible'), add('/sites/2', true)];
    await press(NOTICES);
    expect([typing.orders.length, other.orders.length]).toEqual([0, 1]);
  });

  it('does not wait long for a window that sleeps', async () => {
    vi.useFakeTimers();
    const window = add('/sites/1', null);
    const pressed = press(NOTICES);
    // After a second, Firefox does not let it open one any more.
    await vi.advanceTimersByTimeAsync(500);
    await pressed;
    expect(openWindow).toHaveBeenCalledTimes(1);
    expect(window.orders).toEqual([]);
  });
});
