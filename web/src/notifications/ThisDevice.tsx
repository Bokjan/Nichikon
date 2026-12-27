import { type RefObject, useLayoutEffect, useRef, useState } from 'react';
import { take } from '../api/client';
import { ApiError } from '../api/errors';
import { messageFor } from '../api/messages';
import { HomeScreenSteps } from '../pwa/InstallHint';
import { useSession } from '../session/context';
import styles from '../settings/Settings.module.css';
import { useAction } from '../settings/useAction';
import { FactRow, Group } from '../ui/Rows';
import { Switch } from '../ui/Switch';
import ui from '../ui/ui.module.css';
import { checkDevice, type Device, turnOff, turnOn } from './device';
import own from './Notifications.module.css';
import { ASKING, deviceText, RENEWED, TEST_RESULTS, troubleText } from './texts';
import type { useDevice } from './useDevice';

const LABEL = '通知を受け取る';

/** Whether this browser gets notifications, with a switch where the user can change that. */
export function ThisDevice({ device, isUncertain, refetch, show }: ReturnType<typeof useDevice>) {
  const session = useSession();
  const change = useAction();
  const [isAsking, setAsking] = useState(false);
  const text = useRef<HTMLParagraphElement>(null);
  const use = useFocusKept(text, device?.kind);

  const turn = (isOn: boolean) => {
    use();
    // First of all, and directly in the press: an iPhone would refuse it after anything that takes time.
    const asked = isOn ? Notification.requestPermission() : null;
    if (asked && Notification.permission === 'default') {
      setAsking(true);
      void asked.finally(() => setAsking(false));
    }
    void change.run(async () => {
      if (asked) await show(await turnOn(session, asked));
      else if (device?.kind === 'on') await show(await turnOff(session, device.address));
    });
  };

  const isSwitch = device?.kind === 'on' || device?.kind === 'off' || device?.kind === 'denied';
  const pending = change.isPending ? '処理中' : isUncertain ? '確認中' : undefined;
  return (
    <Group>
      {isSwitch ? (
        <li>
          <Switch
            label={LABEL}
            isOn={device.kind === 'on'}
            pending={pending}
            isDisabled={device.kind === 'denied' || pending !== undefined}
            onChange={turn}
          />
        </li>
      ) : (
        <FactRow label={LABEL} value={unavailableText(device)} />
      )}
      {device && (
        <li className={styles.entry}>
          <div className={own.explanation}>
            {/* Both are always there, because screen readers only notice changes inside of them. */}
            <div role="status">
              <p ref={text} tabIndex={-1} className={styles.muted}>
                {isAsking ? ASKING : isUncertain ? '確認しています…' : deviceText(device)}
              </p>
            </div>
            <p role="alert" className={ui.error}>
              {change.error !== null
                ? messageFor(change.error)
                : !change.isPending &&
                  device.kind === 'off' &&
                  device.error !== null &&
                  troubleText(device.error)}
            </p>
            {device.kind === 'home_screen' && <HomeScreenSteps />}
          </div>
          {device.kind === 'unknown' && (
            <button
              type="button"
              className={ui.action}
              onClick={() => {
                use();
                void refetch();
              }}
            >
              もう一度確認
            </button>
          )}
        </li>
      )}
      {device?.kind === 'on' && <Test address={device.address} onUse={use} show={show} />}
    </Group>
  );
}

const unavailableText = (device: Device | null) =>
  device === null ? '確認しています…' : device.kind === 'unknown' ? '確認できません' : '使えません';

/**
 * If what was pressed disappears together with the old state, the focus goes to the text about the new one. The result
 * has to be called for each press: most changes come by themselves, and must not move anything.
 */
function useFocusKept(text: RefObject<HTMLElement | null>, kind: Device['kind'] | undefined) {
  const isUsed = useRef(false);
  // biome-ignore lint/correctness/useExhaustiveDependencies: only when the state changes
  useLayoutEffect(() => {
    if (isUsed.current && document.activeElement === document.body) {
      text.current?.focus({ preventScroll: true });
    }
    isUsed.current = false;
  }, [kind]);
  return () => {
    isUsed.current = true;
  };
}

interface TestProps {
  /** The hash of that of this browser. */
  readonly address: string;
  readonly onUse: () => void;
  readonly show: (device: Device) => Promise<void>;
}

function Test({ address, onUse, show }: TestProps) {
  const session = useSession();
  const { run, isPending, error } = useAction();
  const [result, setResult] = useState('');

  /** The server has just found out that the push service does not know this browser, or knew it before the page did. */
  const renew = async () => {
    const device = await checkDevice(session);
    await show(device);
    if (device.kind === 'on') setResult(RENEWED);
  };
  const test = async () => {
    setResult('');
    try {
      const body = { address_hash: address };
      const path = '/api/v1/account/push-subscription/test';
      const { result } = await take(session.api.POST(path, { body }));
      if (result === 'ended') await renew();
      else setResult(TEST_RESULTS[result]);
    } catch (error) {
      if (!(error instanceof ApiError) || error.code !== 'not_subscribed') throw error;
      await renew();
    }
  };
  return (
    <li className={styles.entry}>
      <h3>届くか試す</h3>
      <button
        type="button"
        className={ui.action}
        // Not `disabled`, which would take the focus away.
        aria-disabled={isPending || undefined}
        onClick={() => {
          onUse();
          void run(test);
        }}
      >
        {isPending ? '送っています…' : 'テスト通知を送る'}
      </button>
      <div className={styles.result}>
        <p role="status">{result}</p>
        <p role="alert" className={ui.error}>
          {error !== null && messageFor(error)}
        </p>
      </div>
    </li>
  );
}
