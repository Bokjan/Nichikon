import type { ReactNode } from 'react';
import type { Site } from '../../api/client';
import { NoCharts } from '../../charts/parts';
import { NONE, withUnit } from '../../format';
import { Badge } from '../../ui/Badge';
import ui from '../../ui/ui.module.css';
import { shortMomentText } from '../notes';
import type { Period } from '../period';
import styles from './Details.module.css';

/** 「12:04時点」 if something is old. */
export function Late({ asOf, site, period }: { asOf: number | null; site: Site; period: Period }) {
  if (asOf === null) return null;
  return (
    <p className={ui.remark}>{withUnit(shortMomentText(asOf, site.timezone, period), '時点')}</p>
  );
}

/** In place of what is not there, and as high, so that nothing moves when it comes. */
export function Loading({ hasFailed, height }: { hasFailed: boolean; height: number }) {
  if (hasFailed)
    return <NoCharts text="取得できません。自動でもう一度試します。" height={height} />;
  return <NoCharts text="読み込んでいます…" height={height} />;
}

interface FactProps {
  name: string;
  /** `null` if there is none. Then, `about` says why. */
  value: ReactNode;
  /** What one has to know about it, in a sentence. */
  about?: ReactNode;
}

/** A value with its name, in a list of them. */
export function Fact({ name, value, about }: FactProps) {
  return (
    <div className={styles.fact}>
      <dt>{name}</dt>
      <dd>
        <span className={styles.value}>{value ?? NONE}</span>
        {about && <span className={styles.about}>{about}</span>}
      </dd>
    </div>
  );
}

/** What is known from readings only suffers if some are missing, unlike the energy. */
export function Partial({ isPartial }: { isPartial: boolean }) {
  return (
    isPartial && (
      <p className={styles.note}>
        <Badge>一部欠測</Badge> <span>測定が途切れていた間のことは分かりません。</span>
      </p>
    )
  );
}
