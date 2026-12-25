import { memo, type ReactNode, useRef } from 'react';
import type { Site } from '../../api/client';
import type { Switches } from '../../charts/switches';
import { ChevronDownIcon } from '../../layout/icons';
import { useWide } from '../../layout/useWide';
import ui from '../../ui/ui.module.css';
import { KINDS, type Limits } from '../period';
import { otherIn, type PeriodData, useHours } from '../usePeriod';
import { AverageDay } from './AverageDay';
import { Battery } from './Battery';
import styles from './Details.module.css';
import { Flows } from './Flows';
import { Hours } from './Hours';
import { Peaks } from './Peaks';
import { useSeen } from './screen';
import type { DetailName, DetailsState } from './state';
import { useDayHours } from './useDayHours';

const TITLES: Record<DetailName, string> = {
  hours: '多かった時間帯',
  average: '平均的な一日',
  flows: '発電と消費の内訳',
  battery: '蓄電池',
  peaks: '最大電力',
};

interface Props {
  data: PeriodData;
  site: Site;
  limits: Limits;
  state: DetailsState;
  change: (state: DetailsState) => void;
  /** What is off in the legends. */
  switches: Switches;
  /** Whether somebody is looking. */
  canFetch: boolean;
}

/**
 * 「詳しく」: what goes beyond the totals and the charts. On a phone, everything is folded, and what only that needs
 * is not fetched before. On a wide screen, it is there, and fetched when one comes near it.
 */
export default memo(function Details(props: Props) {
  const { data, site, limits, state, change, switches, canFetch } = props;
  const { period } = data;
  const isWide = useWide();
  const isOpen = (name: DetailName) => isWide || state.open.includes(name);
  const toggle = (name: DetailName) => {
    const others = state.open.filter((open) => open !== name);
    change({ ...state, open: others.length < state.open.length ? others : [...others, name] });
  };
  const hasHours = HAS_HOURS.has(period.kind);
  const place = useRef<HTMLDivElement>(null);
  const isSeen = useSeen(place);
  const wantsHours = hasHours && (isOpen('hours') || isOpen('average')) && isSeen;
  const hours = useHours(site, period, canFetch && wantsHours);
  const byDay = useDayHours(period, hours, limits, site);
  const item = (name: DetailName, content: () => ReactNode) => (
    <Item
      title={TITLES[name]}
      name={name}
      isOpen={isOpen(name)}
      toggle={isWide ? null : () => toggle(name)}
    >
      {content}
    </Item>
  );
  return (
    <section aria-labelledby="details" className={styles.section}>
      <div className={ui.head}>
        <h2 id="details" className={ui.title}>
          詳しく
        </h2>
        {otherIn(data.comparison) && (
          <p className={ui.remark}>{KINDS[period.kind].self}だけの値です。</p>
        )}
      </div>
      <div
        className={isWide ? styles.items : `${ui.card} ${ui.group} ${styles.items}`}
        ref={place}
        data-wide={isWide || undefined}
      >
        {hasHours &&
          item('hours', () => (
            <Hours
              {...{ period, site }}
              hours={byDay}
              shown={state.shown}
              choose={(shown) => change({ ...state, shown })}
            />
          ))}
        {hasHours && item('average', () => <AverageDay {...{ period, switches }} hours={byDay} />)}
        {item('flows', () => (
          <Flows summary={data.summary} />
        ))}
        {item('peaks', () => (
          <Peaks {...{ data, site }} />
        ))}
        {item('battery', () => (
          <Battery {...{ data, limits, site }} />
        ))}
      </div>
      {period.kind === 'all' && (
        <p className={styles.note}>
          「{TITLES.hours}」と「{TITLES.average}」は、月か年を選ぶと表示されます。
        </p>
      )}
    </section>
  );
});

/**
 * The kinds of period that show their hours. In a day and in a week, the curves do so already, and too few days
 * make no pattern. Of all of the time, there would be too many.
 */
const HAS_HOURS: ReadonlySet<string> = new Set(['month', 'year']);

interface ItemProps {
  name: DetailName;
  title: string;
  isOpen: boolean;
  /** `null` if it cannot be folded. */
  toggle: (() => void) | null;
  children: () => ReactNode;
}

function Item({ name, title, isOpen, toggle, children }: ItemProps) {
  return (
    <section
      className={toggle ? styles.item : `${ui.card} ${styles.item}`}
      data-name={name}
      data-open={isOpen || undefined}
      aria-labelledby={`detail-${name}`}
    >
      <h3 id={`detail-${name}`} className={styles.name}>
        {toggle ? (
          <button
            type="button"
            className={`${ui.row} ${styles.toggle}`}
            aria-expanded={isOpen}
            onClick={toggle}
          >
            {title}
            <ChevronDownIcon />
          </button>
        ) : (
          title
        )}
      </h3>
      {isOpen && <div className={styles.content}>{children()}</div>}
    </section>
  );
}
