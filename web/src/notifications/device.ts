import { take } from '../api/client';
import { isTemporary } from '../api/errors';
import { isIos, isStandalone } from '../pwa/install';
import { findWorker } from '../pwa/register';
import type { Session } from '../session/session';
import { sha256, toBase64Url } from './encoding';
import { forget, isRemembered, remember } from './memory';

/*
 * Whether this browser gets notifications. Three have to agree on that: the browser, which has the permission of the
 * user, its subscription at its push service, and the server, which has the address of that subscription for this login.
 * Each of them can change without the others.
 */

/** Why this browser can have none, whatever the server says. */
type Obstacle =
  | 'insecure'
  /** An iPhone or iPad has them only in an app on its Home Screen. */
  | 'home_screen'
  | 'old_ios'
  | 'unsupported';

export type Device =
  | { readonly kind: Obstacle }
  /** The server sends none to anybody. */
  | { readonly kind: 'not_set_up' }
  /** There is no service worker, see `findWorker`. */
  | { readonly kind: 'no_worker' }
  /** The browser refuses them, and does not ask any more. */
  | { readonly kind: 'denied' }
  /** All three agree. */
  | { readonly kind: 'on' }
  | {
      readonly kind: 'off';
      /** This user had turned it on here. */
      readonly wasOn: boolean;
      /** The browser will ask the user first. */
      readonly asks: boolean;
      /** Why it could not be turned on just now. */
      readonly error: unknown;
    }
  /** The server cannot be asked. */
  | { readonly kind: 'unknown'; readonly error: unknown };

/** What the browser has against it, after having been asked to turn it on. */
export class BrowserError extends Error {
  readonly reason: 'not_allowed' | 'no_service';

  constructor(reason: BrowserError['reason']) {
    super(reason);
    this.reason = reason;
  }
}

/** The browser asks its push service, which it may not reach. It has no limit of its own. */
const SUBSCRIBE_MS = 30_000;
/** How long to wait for another tab. */
const TURN_MS = 20_000;
/** At the start, everything that is shown comes first. */
const START_MS = 3000;

function obstacle(): Obstacle | null {
  if (!window.isSecureContext) return 'insecure';
  if (isIos() && !isStandalone()) return 'home_screen';
  const isThere =
    'serviceWorker' in navigator && 'PushManager' in window && 'Notification' in window;
  if (isThere) return null;
  return isIos() ? 'old_ios' : 'unsupported';
}

/** The last one within this page, where the browser has no locks. */
let last: Promise<unknown> = Promise.resolve();

/**
 * One after the other, in all tabs: two at once could each remove what the other has just registered. A tab that the
 * browser has put to sleep in the middle of it holds the others up only for a while.
 */
function inTurn<T>(run: () => Promise<T>): Promise<T> {
  if (!('locks' in navigator)) {
    const next = last.then(run);
    last = next.catch(() => {});
    return next;
  }
  return new Promise((resolve, reject) => {
    let isRunning = false;
    const start = async () => {
      isRunning = true;
      await run().then(resolve, reject);
    };
    navigator.locks
      .request('nichikon.notifications', { signal: AbortSignal.timeout(TURN_MS) }, start)
      .catch(() => {
        if (!isRunning) void start();
      });
  });
}

/**
 * Finds out how it is. If this user has turned it on in this browser and it has come apart since, it is put right:
 * after a login, with a new key of the server, or if the push service has given up the old address. The user is never
 * asked for anything.
 *
 * Throws only if the session ends.
 */
export const checkDevice = (session: Session): Promise<Device> =>
  inTurn(() => check(session, false));

/**
 * Turns it on. `asked` is the answer to `Notification.requestPermission()`, which has to be called directly in the
 * press: after anything that takes time, an iPhone would refuse it.
 */
export async function turnOn(
  session: Session,
  asked: Promise<NotificationPermission>,
): Promise<Device> {
  // Can take as long as the user likes, so the other tabs do not wait for it.
  await asked;
  return inTurn(() => check(session, true));
}

/** Turns it off. Throws if it is still on. */
export function turnOff(session: Session): Promise<Device> {
  const { api, signal, account } = session;
  return inTurn(async () => {
    await forget(account.username);
    // One of the two is enough for nothing to arrive any more. The server forgets an address that has gone when it next
    // sends something there.
    let failure: unknown = null;
    await unsubscribe().catch((error) => {
      failure = error;
    });
    await take(api.DELETE('/api/v1/account/push-subscription')).catch((error) => {
      signal.throwIfAborted();
      failure = error;
    });
    const device = await check(session, false);
    if (device.kind === 'on') throw failure;
    return device;
  });
}

async function check(session: Session, isWanted: boolean): Promise<Device> {
  const { api, signal } = session;
  const { username } = session.account;
  const kind = obstacle();
  let server: Awaited<ReturnType<typeof ask>>;
  const ask = () => take(api.GET('/api/v1/account/push-subscription'));
  try {
    server = await ask();
  } catch (error) {
    signal.throwIfAborted();
    return kind === null ? { kind: 'unknown', error } : { kind };
  }
  // Comes first: nobody should add the app to the Home Screen for nothing.
  if (!server.server_key) return { kind: 'not_set_up' };
  if (kind !== null) return { kind };
  const worker = await findWorker();
  if (!worker) return { kind: 'no_worker' };
  const { permission } = Notification;
  if (permission === 'denied') return { kind: 'denied' };
  const subscription = await worker.pushManager.getSubscription();
  if (permission === 'granted' && subscription) {
    const isKnown = server.address_hash === (await sha256(subscription.endpoint));
    if (isKnown && isFor(subscription, server.server_key)) {
      await remember(username);
      return { kind: 'on' };
    }
  }
  const wasOn = await isRemembered(username);
  const asks = permission === 'default';
  const off = (error: unknown): Device => ({ kind: 'off', wasOn, asks, error });
  if (asks) return off(isWanted ? new BrowserError('not_allowed') : null);
  if (!wasOn && !isWanted) return off(null);
  try {
    await register(session, worker, server.server_key);
  } catch (error) {
    signal.throwIfAborted();
    // It may have worked all the same.
    return isTemporary(error) ? { kind: 'unknown', error } : off(error);
  }
  await remember(username);
  return { kind: 'on' };
}

/** Old browsers do not say for which key it is. */
function isFor({ options }: PushSubscription, serverKey: string): boolean {
  const key = options?.applicationServerKey;
  return !key || toBase64Url(key) === serverKey;
}

/**
 * Always with a new subscription. The server may not know the old one because its push service has given it up, which
 * the browser does not notice, and one for another key cannot be used at all.
 */
async function register(
  { api, signal }: Session,
  { pushManager }: ServiceWorkerRegistration,
  serverKey: string,
): Promise<void> {
  const old = await pushManager.getSubscription();
  await old?.unsubscribe();
  signal.throwIfAborted();
  const options = { userVisibleOnly: true, applicationServerKey: serverKey };
  const subscription = await limited(pushManager.subscribe(options)).catch(() => {
    throw new BrowserError('no_service');
  });
  const keyOf = (name: PushEncryptionKeyName) =>
    toBase64Url(subscription.getKey(name) ?? new ArrayBuffer(0));
  const body = {
    address: subscription.endpoint,
    p256dh: keyOf('p256dh'),
    auth: keyOf('auth'),
    origin: window.location.origin,
  };
  try {
    // Is not sent if a logout has begun, which then removes the subscription as well.
    await take(api.PUT('/api/v1/account/push-subscription', { body }));
  } catch (error) {
    if (!isTemporary(error)) await subscription.unsubscribe().catch(() => {});
    throw error;
  }
}

function limited<T>(work: Promise<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('no answer')), SUBSCRIBE_MS);
    work.then(resolve, reject).finally(() => clearTimeout(timer));
  });
}

const find = async () =>
  'serviceWorker' in navigator ? navigator.serviceWorker.getRegistration() : undefined;

async function unsubscribe(): Promise<void> {
  const subscription = await (await find())?.pushManager?.getSubscription();
  await subscription?.unsubscribe();
}

/**
 * After a start or a login, puts right what has come apart, without being noticed. Asks nobody anything unless this user
 * has turned it on here and the browser still allows it. Returns a function that calls it off.
 */
export function keepDevice(session: Session): () => void {
  if (obstacle() !== null || Notification.permission !== 'granted') return () => {};
  const timer = setTimeout(async () => {
    try {
      if (await isRemembered(session.account.username)) await checkDevice(session);
    } catch {
      // The session has ended, or something in the browser is broken. The page about notifications says how it is.
    }
  }, START_MS);
  return () => clearTimeout(timer);
}

/**
 * For a logout: the server removes the registration together with the session, and this removes what is left in the
 * browser, with the notifications that are still shown. Never fails, and nothing has to wait for it. Who has turned it
 * on is remembered, for the next login.
 */
export async function leaveDevice(): Promise<void> {
  if (obstacle() !== null) return;
  try {
    await inTurn(async () => {
      const shown = (await (await find())?.getNotifications()) ?? [];
      for (const notification of shown) notification.close();
      await unsubscribe();
    });
  } catch {
    // Nothing is sent to it any more in any case.
  }
}
