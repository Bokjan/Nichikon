import { memo, type ReactNode, useRef } from 'react';
import type { Site } from '../../api/client';
import type { Switches } from '../../charts/switches';
import { ChevronDownIcon } from '../../layout/icons';
import { useSeen } from '../../layout/near';
import { useWide } from '../../layout/useWide';
import ui from '../../ui/ui.module.css';
import { KINDS, type Kind, type Limits } from '../period';
import { otherIn, type PeriodData, useHours } from '../usePeriod';
import { AverageDay } from './AverageDay';
import { Battery } from './Battery';
import styles from './Details.module.css';
import { Flows } from './Flows';
import { Hours } from './Hours';
import { Peaks } from './Peaks';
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
  const hasAverage = HAS_AVERAGE.has(period.kind);
  const place = useRef<HTMLDivElement>(null);
  const isSeen = useSeen(place);
  const wantsHours = ((hasHours && isOpen('hours')) || (hasAverage && isOpen('average'))) && isSeen;
  const hours = useHours(site, period, canFetch && wantsHours);
  const byDay = useDayHours(period, hours, limits, site);
  const item = (name: DetailName, content: () => ReactNode, isComing = false) => (
    <Item
      isComing={isComing}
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
          item(
            'hours',
            () => (
              <Hours
                {...{ period, site }}
                hours={byDay}
                shown={state.shown}
                choose={(shown) => change({ ...state, shown })}
              />
            ),
            byDay.places === null,
          )}
        {hasAverage &&
          item(
            'average',
            () => <AverageDay {...{ period, switches }} hours={byDay} />,
            byDay.places === null,
          )}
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
          「{TITLES.hours}」は週・月・年、「{TITLES.average}」は月・年を選ぶと表示されます。
        </p>
      )}
    </section>
  );
});

/**
 * The kinds of period that show each of their hours. In a day, the charts do so already, and of all of the time, there
 * would be too many.
 */
const HAS_HOURS: ReadonlySet<Kind> = new Set<Kind>(['week', 'month', 'year']);
/** Those with enough days to say what is usual at an hour, on weekdays as well as on weekends. See `LEAST_DAYS`. */
const HAS_AVERAGE: ReadonlySet<Kind> = new Set<Kind>(['month', 'year']);

interface ItemProps {
  name: DetailName;
  title: string;
  isOpen: boolean;
  /** What it needs has not been fetched yet. */
  isComing: boolean;
  /** `null` if it cannot be folded. */
  toggle: (() => void) | null;
  children: () => ReactNode;
}

function Item({ name, title, isOpen, isComing, toggle, children }: ItemProps) {
  return (
    <section
      className={toggle ? styles.item : `${ui.card} ${styles.item}`}
      data-name={name}
      data-open={isOpen || undefined}
      data-coming={isComing || undefined}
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
