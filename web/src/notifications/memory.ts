import { sha256 } from './encoding';

/**
 * Who has turned notifications on in this browser, so that they come back with the next login. A browser that is shared
 * can have several of them.
 *
 * It outlives the logout, so it has no names: only a salted hash of each, which is enough to recognise somebody who
 * has logged in. One entry a user, `<salt>.<hash>`, with a space between them.
 */
export const MEMORY_KEY = 'nichikon.notifications';

/** Far more than people who share a browser. The oldest goes. */
const MOST = 10;

const hashOf = (salt: string, username: string) => sha256(`${salt} ${username}`);

/** Without storage, nobody is remembered. Then somebody has to turn it on again after a login. */
function read(): string[] {
  try {
    return (localStorage.getItem(MEMORY_KEY) ?? '').split(' ').filter(Boolean);
  } catch {
    return [];
  }
}

function write(entries: readonly string[]): void {
  try {
    if (entries.length > 0) localStorage.setItem(MEMORY_KEY, entries.join(' '));
    else localStorage.removeItem(MEMORY_KEY);
  } catch {
    // Forbidden or full.
  }
}

async function isOf(entry: string, username: string): Promise<boolean> {
  const [salt = '', hash] = entry.split('.');
  return hash === (await hashOf(salt, username));
}

/** The entry of this user, if there is one. */
async function find(username: string): Promise<string | undefined> {
  for (const entry of read()) {
    if (await isOf(entry, username)) return entry;
  }
  return undefined;
}

export const isRemembered = async (username: string) => (await find(username)) !== undefined;

export async function remember(username: string): Promise<void> {
  if (await isRemembered(username)) return;
  const salt = crypto.randomUUID();
  const entry = `${salt}.${await hashOf(salt, username)}`;
  write([...read(), entry].slice(-MOST));
}

export async function forget(username: string): Promise<void> {
  const own = await find(username);
  if (own !== undefined) write(read().filter((entry) => entry !== own));
}
