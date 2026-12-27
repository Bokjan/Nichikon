import { vi } from 'vitest';
import type { Order, Question } from '../worker/messages';

/** A made-up public key, in the form of a real one. */
export const SERVER_KEY = `B${'A'.repeat(85)}E`;
export const OTHER_KEY = `B${'B'.repeat(85)}E`;

const bytesOf = (base64url: string): ArrayBuffer => {
  const text = atob(base64url.replaceAll('-', '+').replaceAll('_', '/'));
  return Uint8Array.from(text, (character) => character.charCodeAt(0)).buffer;
};

/**
 * Stands in for what a browser has for notifications: the permission, the service worker and the subscription. There is
 * no push service behind it.
 */
export class FakeBrowser {
  permission: NotificationPermission = 'default';
  /** What the user says when asked. */
  answer: () => NotificationPermission | Promise<NotificationPermission> = () => 'granted';
  /** The address and the key of the present subscription. */
  subscription: { readonly address: string; readonly key: string } | null = null;
  /** What has been done, in order. */
  readonly calls: string[] = [];
  /** What happens instead of subscribing. */
  onSubscribe: (() => Promise<void>) | null = null;
  onUnsubscribe: (() => Promise<void>) | null = null;
  /** What happens before it says which subscription it has. */
  onLook: (() => Promise<void>) | null = null;
  hasWorker = true;
  /** Titles of the notifications that are still shown. */
  shown: string[] = [];
  #count = 0;
  readonly #permission = new EventTarget();
  readonly #worker = new EventTarget();

  constructor() {
    vi.stubGlobal('isSecureContext', true);
    vi.stubGlobal('PushManager', class {});
    const browser = this;
    vi.stubGlobal('Notification', {
      get permission() {
        return browser.permission;
      },
      requestPermission: () => this.#ask(),
    });
    this.#define('serviceWorker', {
      getRegistration: async () => (this.hasWorker ? this.#registration : undefined),
      addEventListener: this.#worker.addEventListener.bind(this.#worker),
      removeEventListener: this.#worker.removeEventListener.bind(this.#worker),
    });
    this.#define('permissions', { query: async () => this.#permission });
  }

  #define(name: string, value: unknown) {
    Object.defineProperty(navigator, name, { value, configurable: true });
  }

  /** The browser goes back to what the tests usually have. */
  remove(): void {
    for (const name of ['serviceWorker', 'permissions']) Reflect.deleteProperty(navigator, name);
  }

  async #ask(): Promise<NotificationPermission> {
    this.calls.push('ask');
    if (this.permission === 'default') this.permission = await this.answer();
    return this.permission;
  }

  readonly #registration = {
    active: Object.assign(new EventTarget(), { state: 'activated' }),
    installing: null,
    waiting: null,
    getNotifications: async () =>
      this.shown.map((title) => ({
        title,
        close: () => {
          this.shown = this.shown.filter((other) => other !== title);
        },
      })),
    pushManager: {
      getSubscription: async () => {
        await this.onLook?.();
        return this.#present();
      },
      subscribe: async (options: { applicationServerKey: string; userVisibleOnly: boolean }) => {
        this.calls.push('subscribe');
        if (this.permission !== 'granted') throw new DOMException('', 'NotAllowedError');
        if (!options.userVisibleOnly) throw new DOMException('', 'NotAllowedError');
        await this.onSubscribe?.();
        this.subscribe(options.applicationServerKey);
        return this.#present();
      },
    },
  };

  /** As if it had been done before. */
  subscribe(key = SERVER_KEY): string {
    const address = `https://push.example.com/${++this.#count}`;
    this.subscription = { address, key };
    return address;
  }

  #present() {
    const { subscription } = this;
    return (
      subscription && {
        endpoint: subscription.address,
        options: { applicationServerKey: bytesOf(subscription.key) },
        getKey: (name: string) => bytesOf(btoa(name).replaceAll('=', '')),
        unsubscribe: async () => {
          this.calls.push('unsubscribe');
          await this.onUnsubscribe?.();
          this.subscription = null;
          return true;
        },
      }
    );
  }

  /** The user changes it in the settings of the browser. As browsers do, the subscription goes with it. */
  setPermission(permission: NotificationPermission): void {
    this.permission = permission;
    if (permission !== 'granted') this.subscription = null;
    this.#permission.dispatchEvent(new Event('change'));
  }

  /** What the service worker says to the page. Returns the answer, if there is one within a moment. */
  async tell(message: Question | Order): Promise<unknown> {
    const { port1, port2 } = new MessageChannel();
    const answer = new Promise((resolve) => {
      port1.onmessage = ({ data }) => resolve(data);
      setTimeout(resolve, 50, 'no answer');
    });
    this.#worker.dispatchEvent(new MessageEvent('message', { data: message, ports: [port2] }));
    const result = await answer;
    port1.close();
    return result;
  }
}
