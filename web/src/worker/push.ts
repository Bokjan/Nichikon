import type { Order, Question } from './messages';

/*
 * Notifications. Safari from 18.4 on shows them by itself and also opens the page, so nothing in here runs there. Every
 * other browser hands them to the worker.
 */

/** What is shown, taken from a declarative message (`crates/server/src/push/notification.rs`). */
interface Shown {
  readonly title: string;
  readonly body: string;
  readonly tag: string;
  /** The page to which a press leads. */
  readonly address: string;
}

/** As `name.ts` of the pages has it. The worker cannot share code with them. */
export const NAME = 'ひだまり';
/** What Android shows beside the text. */
const ICON = '/icon-192.png';

/**
 * How long a window may take to answer. Firefox lets a worker open one only within a second after the press, and one
 * that sleeps does not answer at all.
 */
const PATIENCE_MS = 400;

export function addNotifications(scope: ServiceWorkerGlobalScope): void {
  scope.addEventListener('push', (event) => {
    const { title, body, tag, address } = read(event.data, scope.location.origin);
    // Whatever came: a browser takes the permission away from a page that shows nothing.
    const shown = scope.registration.showNotification(title, {
      body,
      tag,
      lang: 'ja',
      icon: ICON,
      // Without it, Chrome replaces one with the same tag silently.
      renotify: true,
      data: address,
      // Missing in the types.
    } as NotificationOptions);
    event.waitUntil(shown);
  });
  scope.addEventListener('notificationclick', (event) => {
    event.notification.close();
    event.waitUntil(open(scope, ownAddress(event.notification.data, scope.location.origin)));
  });
}

function read(data: PushMessageData | null, origin: string): Shown {
  let notification: Record<string, unknown> = {};
  try {
    notification = data?.json()?.notification ?? {};
  } catch {
    // Not JSON.
  }
  const { title, body, tag, navigate } = notification;
  if (!isText(title)) {
    return {
      title: NAME,
      body: '通知の内容を表示できませんでした。アプリを開いて確認してください。',
      tag: 'unreadable',
      address: ownAddress(null, origin),
    };
  }
  return {
    title,
    body: isText(body) ? body : '',
    // An empty one is not allowed together with `renotify`.
    tag: isText(tag) ? tag : 'other',
    address: ownAddress(navigate, origin),
  };
}

const isText = (value: unknown): value is string => typeof value === 'string' && value !== '';

/** The first page instead of anything that is not on this server. */
function ownAddress(address: unknown, origin: string): string {
  try {
    const url = new URL(String(address), origin);
    if (isText(address) && url.origin === origin) return url.href;
  } catch {
    // No address at all.
  }
  return new URL('/', origin).href;
}

/**
 * Shows a page in a window that is open, or in a new one. The window decides, since something may have been typed there.
 * It changes the page by itself: `navigate` would load the program anew, and does not work with a window that is not
 * controlled by this worker yet.
 */
async function open({ clients }: ServiceWorkerGlobalScope, address: string): Promise<void> {
  const { pathname, search } = new URL(address);
  const path = pathname + search;
  const all = await clients.matchAll({ type: 'window', includeUncontrolled: true });
  const rank = (client: WindowClient) =>
    client.url === address ? 0 : client.visibilityState === 'visible' ? 1 : 2;
  // The order is otherwise that of the last use.
  const windows = [...all].sort((one, other) => rank(one) - rank(other));
  const answers = windows.map((client) => mayOpen(client, path));
  for (const [index, client] of windows.entries()) {
    if (!(await answers[index])) continue;
    client.postMessage({ kind: 'open', path } satisfies Order);
    // Only one window may be opened or get the focus for each press, so there is no second attempt.
    await client.focus().catch(() => {});
    return;
  }
  await clients.openWindow(address);
}

function mayOpen(client: WindowClient, path: string): Promise<boolean> {
  return new Promise((resolve) => {
    const { port1, port2 } = new MessageChannel();
    const answer = (may: boolean) => {
      port1.close();
      resolve(may);
    };
    port1.onmessage = ({ data }) => answer(data === true);
    setTimeout(answer, PATIENCE_MS, false);
    client.postMessage({ kind: 'may_open', path } satisfies Question, [port2]);
  });
}
