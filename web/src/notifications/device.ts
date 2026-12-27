import { take } from '../api/client';
import { isTemporary } from '../api/errors';
import { limited } from '../limited';
import { isIos, isStandalone } from '../pwa/install';
import { findWorker } from '../pwa/register';
import type { Session } from '../session/session';
import { sha256, toBase64Url } from './encoding';
import { forget, isRemembered, remember } from './memory';

/*
 * Whether this browser gets notifications. Three have to agree on that: the browser, which has the permission of the
 * user, its subscription at its push service, and the server, which has the address of that subscription for this login.
 * Each of them can change without the others.
 *
 * The server can have more than one address for a login: Safari on a Mac hands its cookies to the web app that is added
 * to the Dock. So a browser looks for its own, by its hash, and leaves the others alone.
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
  /** All three agree. `address` is the hash of that of this browser, for the server. */
  | { readonly kind: 'on'; readonly address: string }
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

/** The browser asks its push service, which it may not reach. */
const SUBSCRIBE_MS = 30_000;
/** For everything else that it is asked for. */
const BROWSER_MS = 10_000;
/** How long to wait for another tab. */
const TURN_MS = 20_000;
/** At the start, and when the page is shown again, everything that is shown comes first. */
const START_MS = 3000;
/** How often it is looked at while the app stays open. */
const AGAIN_MS = 60 * 60_000;
/** The same after the first failure. Each one doubles it, since the push service may be asked each time. */
const RETRY_MS = 60_000;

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

/** Turns it off for this browser, which has this `address`. Throws if it is still on. */
export function turnOff(session: Session, address: string): Promise<Device> {
  const { api, signal, account } = session;
  return inTurn(async () => {
    await forget(account.username);
    // One of the two is enough for nothing to arrive any more. The server forgets an address that has gone when it next
    // sends something there. It is told at the same time, and does not wait for a browser that says nothing.
    const body = { address_hash: address };
    const results = await Promise.allSettled([
      take(api.DELETE('/api/v1/account/push-subscription', { body })),
      unsubscribe(),
    ]);
    signal.throwIfAborted();
    const device = await check(session, false);
    if (device.kind === 'on') throw results.find((one) => one.status === 'rejected')?.reason;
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
  let subscription: PushSubscription | null;
  try {
    subscription = await limited(worker.pushManager.getSubscription(), BROWSER_MS);
  } catch (error) {
    return { kind: 'unknown', error };
  }
  if (permission === 'granted' && subscription) {
    const address = await sha256(subscription.endpoint);
    const isKnown = server.address_hashes.includes(address);
    if (isKnown && isFor(subscription, server.server_key)) {
      await remember(username);
      return { kind: 'on', address };
    }
  }
  const wasOn = await isRemembered(username);
  const asks = permission === 'default';
  const off = (error: unknown): Device => ({ kind: 'off', wasOn, asks, error });
  if (asks) return off(isWanted ? new BrowserError('not_allowed') : null);
  if (!wasOn && !isWanted) return off(null);
  let address: string;
  try {
    address = await register(session, worker, server.server_key, subscription);
  } catch (error) {
    signal.throwIfAborted();
    // It may have worked all the same.
    return isTemporary(error) ? { kind: 'unknown', error } : off(error);
  }
  await remember(username);
  return { kind: 'on', address };
}

/** Old browsers do not say for which key it is. */
function isFor({ options }: PushSubscription, serverKey: string): boolean {
  const key = options?.applicationServerKey;
  return !key || toBase64Url(key) === serverKey;
}

/**
 * Always with a new subscription. The server may not know the old one because its push service has given it up, which
 * the browser does not notice, and one for another key cannot be used at all. Returns the hash of the new address.
 */
async function register(
  { api, signal }: Session,
  { pushManager }: ServiceWorkerRegistration,
  serverKey: string,
  old: PushSubscription | null,
): Promise<string> {
  const options = { userVisibleOnly: true, applicationServerKey: serverKey };
  let subscription: PushSubscription;
  try {
    if (old) await limited(old.unsubscribe(), BROWSER_MS);
    signal.throwIfAborted();
    subscription = await limited(pushManager.subscribe(options), SUBSCRIBE_MS);
  } catch {
    signal.throwIfAborted();
    throw new BrowserError('no_service');
  }
  const keyOf = (name: PushEncryptionKeyName) =>
    toBase64Url(subscription.getKey(name) ?? new ArrayBuffer(0));
  const body = {
    address: subscription.endpoint,
    p256dh: keyOf('p256dh'),
    auth: keyOf('auth'),
    origin: window.location.origin,
    // Goes at once then, and not only when the push service says that nobody is there any more.
    replaces: old && (await sha256(old.endpoint)),
  };
  try {
    // Is not sent if a logout has begun, which then removes the subscription as well.
    await take(api.PUT('/api/v1/account/push-subscription', { body }));
  } catch (error) {
    if (!isTemporary(error)) await limited(subscription.unsubscribe(), BROWSER_MS).catch(() => {});
    throw error;
  }
  return sha256(subscription.endpoint);
}

const find = async () =>
  'serviceWorker' in navigator ? navigator.serviceWorker.getRegistration() : undefined;

function unsubscribe(): Promise<void> {
  const run = async () => {
    const subscription = await (await find())?.pushManager?.getSubscription();
    await subscription?.unsubscribe();
  };
  return limited(run(), BROWSER_MS);
}

const isHidden = () => document.visibilityState === 'hidden';

/**
 * Puts right what has come apart, without being noticed: after a start or a login, and again when the page is shown
 * after an hour, or sooner if that has failed. An app can stay in the memory of a phone for weeks. Asks nobody anything
 * unless this user has turned it on here and the browser still allows it. Returns a function that calls it off.
 */
export function keepDevice(session: Session): () => void {
  if (obstacle() !== null) return () => {};
  let isRunning = false;
  let last: { readonly at: number; readonly pause: number } | null = null;
  let retryIn = RETRY_MS;

  const look = async () => {
    if (isRunning || isHidden() || Notification.permission !== 'granted') return;
    // Negative if the clock has been set back.
    const passed = last && Date.now() - last.at;
    if (last && passed !== null && passed >= 0 && passed < last.pause) return;
    isRunning = true;
    let isRight = false;
    try {
      if (!(await isRemembered(session.account.username))) return;
      isRight = (await checkDevice(session)).kind === 'on';
    } catch {
      // The session has ended, or something in the browser is broken. The page about notifications says how it is.
    } finally {
      isRunning = false;
    }
    last = { at: Date.now(), pause: isRight ? AGAIN_MS : retryIn };
    retryIn = isRight ? RETRY_MS : Math.min(retryIn * 2, AGAIN_MS);
  };

  let timer = setTimeout(look, START_MS);
  const hear = () => {
    clearTimeout(timer);
    if (!isHidden()) timer = setTimeout(look, START_MS);
  };
  document.addEventListener('visibilitychange', hear);
  return () => {
    clearTimeout(timer);
    document.removeEventListener('visibilitychange', hear);
  };
}

async function closeAll(): Promise<void> {
  const shown = (await (await find())?.getNotifications()) ?? [];
  for (const notification of shown) notification.close();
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
      await limited(closeAll(), BROWSER_MS).catch(() => {});
      await unsubscribe();
    });
  } catch {
    // Nothing is sent to it any more in any case.
  }
}
