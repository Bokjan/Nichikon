import { useQueryClient } from '@tanstack/react-query';
import { useEffect } from 'react';
import { useParams } from 'react-router';
import type { Site } from '../api/client';
import { useSites } from '../layout/Layout';
import { SharedMark } from '../layout/SiteLinks';
import { findSite, rememberSite } from '../layout/sites';
import type { LiveSnapshot } from '../live/connection';
import { useAge, useLive } from '../live/useLive';
import { Heading } from './Heading';
import { SiteNotFoundPage } from './NotFoundPage';
import { describeReading, formatTime } from './reading';
import styles from './SitePage.module.css';

/** A few readings may be late or lost. */
const RECENT_S = 10;

/** 「現在」 of the home in the address. */
export function SitePage() {
  const site = findSite(useSites(), useParams().id);
  // With a key, nothing of one home can be left on the screen of the next.
  return site ? <Present key={site.id} site={site} /> : <SiteNotFoundPage />;
}

function Present({ site }: { site: Site }) {
  const queries = useQueryClient();
  const live = useLive(site.id);
  const age = useAge(live.reading);
  const isMissing = live.status === 'not_found';
  useEffect(() => {
    if (!isMissing) rememberSite(site);
    // The list still has it, and would lead back here.
    else void queries.invalidateQueries({ queryKey: ['sites'] });
  }, [isMissing, site, queries]);

  if (isMissing) return <SiteNotFoundPage />;
  return (
    <>
      <div className={styles.head}>
        <Heading title={site.name} className={styles.title} />
        <SharedMark site={site} />
        <Status live={live} age={age} />
      </div>
      <Values site={site} live={live} age={age} />
    </>
  );
}

interface LiveProps {
  live: LiveSnapshot;
  /** Of the reading, in seconds. */
  age: number | null;
}

/** New values come every 2 seconds, unless something between here and the device is broken. */
function isRealTime({ live: { state }, age }: LiveProps): boolean {
  const { online, device } = state?.collector ?? {};
  return online === true && device === 'found' && age !== null && age <= RECENT_S;
}

function Status({ live, age }: LiveProps) {
  return (
    // Always there, because screen readers only notice changes inside of it.
    <p role="status" className={styles.status}>
      {live.isLost ? (
        'サーバーに接続できません。つながると自動で更新を再開します。'
      ) : live.status === 'connected' ? (
        isRealTime({ live, age }) && 'リアルタイム'
      ) : (
        <span className={styles.connecting}>接続しています…</span>
      )}
    </p>
  );
}

function Values({ site, live, age }: LiveProps & { site: Site }) {
  if (!live.reading) return live.state && <p>まだ測定値がありません。</p>;
  return (
    <>
      <dl className={styles.values}>
        {describeReading(live.reading.value).map(({ name, text }, index) => (
          // biome-ignore lint/suspicious/noArrayIndexKey: always the same rows, whose names change
          <div key={index}>
            <dt>{name}</dt>
            <dd>{text}</dd>
          </div>
        ))}
      </dl>
      <p className={styles.time}>
        最終更新 {formatTime(live.reading.value.ts, site.timezone)}（{age} 秒前）
      </p>
    </>
  );
}
