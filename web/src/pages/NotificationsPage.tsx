import type { ReactNode } from 'react';
import { withUnit } from '../format';
import { Homes } from '../notifications/Homes';
import styles from '../notifications/Notifications.module.css';
import { ThisDevice } from '../notifications/ThisDevice';
import { useDevice } from '../notifications/useDevice';
import { Page } from '../ui/Page';
import { Section } from '../ui/Section';

/** 「通知」: whether this device gets them, and of what in each home. */
export function NotificationsPage() {
  const state = useDevice(true);
  const { device } = state;
  return (
    <Page title="通知" back={{ to: '/account', label: 'アカウント' }}>
      <Part title="この端末">
        <ThisDevice {...state} />
      </Part>
      {/* If there are none on this server, there is nothing to choose. */}
      {device && device.kind !== 'not_set_up' && (
        <>
          <Part title="通知する内容">
            <p className={styles.about}>
              選んだことが起きたときと、終わったときに通知します。ここでの設定は、通知をオンにしているあなたのすべての端末に共通です。
            </p>
            <Homes />
          </Part>
          <Limits />
        </>
      )}
    </Page>
  );
}

function Part({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section aria-label={title} className={styles.part}>
      <h2 className={styles.title}>{title}</h2>
      {children}
    </section>
  );
}

/** What nobody should rely on. */
function Limits() {
  return (
    <Section title="ご注意">
      <ul className={styles.limits}>
        <li>
          通知は、遅れることも、届かないこともあります。安全のための警報としては使わないでください。
        </li>
        <li>サーバーが止まっている間は、通知を送れません。</li>
        <li>
          停電でルーターなどの電源も切れると、自立運転に切り替わったことは通知できません。通知できるのは、コレクターと通信できないことだけです。
        </li>
        <li>
          このアプリを{withUnit(90, '日間')}
          開かないと、自動的にログアウトされ、通知も届かなくなります。
        </li>
      </ul>
    </Section>
  );
}
