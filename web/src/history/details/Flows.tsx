import type { Summary } from '../../api/client';
import type { Key } from '../../charts/parts';
import {
  type Destinations,
  destinationOf,
  type Part,
  type Split,
  sourceOf,
} from '../../energy/split';
import type { Part as Fetched } from '../../energy/update';
import { NONE, withUnit } from '../../format';
import styles from './Details.module.css';
import { Loading } from './parts';

/** Where the generated energy went, and where the used energy came from. */
export function Flows({ summary }: { summary: Fetched<Summary> }) {
  if (!summary.value) return <Loading hasFailed={summary.hasFailed} height={12} />;
  const { energy } = summary.value;
  return (
    <>
      <Generated split={destinationOf(energy)} />
      <Used split={sourceOf(energy)} />
      <p className={styles.note}>{ABOUT_PARTS}</p>
    </>
  );
}

/** What the parts mean, and what they take for granted. */
export const ABOUT_PARTS =
  '「直接使った分」は、充電がすべて太陽光によるものとした推定です。買電でも充電した期間は、実際より少なくなります。変換で失われた分も含まれます。「自給分」は、太陽光と蓄電池でまかなった分です。';

export const PROBLEMS: Record<NonNullable<Destinations['problem']>, (name: string) => string> = {
  unknown: (name) => `${name}の内訳は分かりません。`,
  nothing: (name) => `${name}はありませんでした。`,
  more_sold: () => '売電が発電を上回ったため、内訳を表示できません。',
  more_bought: () => '蓄電池への充電などで、買電が消費を上回りました。',
  charge_unknown: () => '充電の値がないため、直接使った分と充電を分けられません。',
  more_charged: () =>
    '充電と売電の合計が発電を上回ったため、直接使った分と充電を分けられません。買電でも充電したときなどに起こります。',
};

/** The parts are in the colours of what they are about everywhere else. */
function Generated({ split }: { split: Destinations }) {
  const { parts, kept } = split;
  return (
    <Divided
      name="発電"
      split={split}
      rows={
        parts && [
          { place: 'solar', name: '直接使った分', part: kept?.direct ?? null },
          { place: 'battery', name: '充電', part: kept?.charged ?? null },
          { place: 'sold', name: '売電', part: parts.grid },
        ]
      }
      // Of both parts together. It is known without them as well.
      sum={parts && { name: '自家消費率', about: '直接使った分と充電', part: parts.own }}
    />
  );
}

function Used({ split }: { split: Split }) {
  const { parts } = split;
  return (
    <Divided
      name="消費"
      split={split}
      rows={
        parts && [
          { place: 'house', name: '自給分', about: '自給率', part: parts.own },
          { place: 'grid', name: '買電', part: parts.grid },
        ]
      }
    />
  );
}

interface Row {
  readonly place: Key['place'];
  readonly name: string;
  /** What its share is called. */
  readonly about?: string;
  /** `null` if it is not known. */
  readonly part: Part | null;
}

interface Props {
  name: string;
  split: Pick<Destinations, 'total' | 'problem'>;
  rows: readonly Row[] | null;
  /** Some of the parts together. */
  sum?: { readonly name: string; readonly about: string; readonly part: Part } | null;
}

/** An amount as a bar of its parts. */
function Divided({ name, split, rows, sum }: Props) {
  const { total, problem } = split;
  // What is left for those that are not known.
  const known = rows?.reduce((all, { part }) => all + (part?.percent ?? 0), 0) ?? 0;
  const hasUnknown = rows?.some(({ part }) => part === null) && known < 100;
  return (
    <div className={styles.divided}>
      <h4 className={styles.whole}>
        {name} <span className={styles.value}>{withUnit(total, 'kWh')}</span>
      </h4>
      {rows && (
        <>
          <div className={styles.parts} aria-hidden="true">
            {hasUnknown && <span data-unknown style={{ flexGrow: 100 - known }} />}
            {rows.map(
              ({ name, place, part }) =>
                part !== null &&
                part.percent > 0 && (
                  <span key={name} data-place={place} style={{ flexGrow: part.percent }} />
                ),
            )}
          </div>
          <ul className={styles.keys}>
            {rows.map(({ name, place, about, part }) => (
              <li key={name} data-place={place}>
                <span className={styles.key}>{name}</span> <strong>{part?.share ?? NONE}</strong>
                {about && `（${about}）`}{' '}
                {part && <span className={styles.amount}>{withUnit(part.amount, 'kWh')}</span>}
              </li>
            ))}
          </ul>
        </>
      )}
      {sum && (
        <p className={styles.sum}>
          {sum.name} <strong>{sum.part.share}</strong>（{sum.about}）{' '}
          <span className={styles.amount}>{withUnit(sum.part.amount, 'kWh')}</span>
        </p>
      )}
      {problem !== null && <p className={styles.note}>{PROBLEMS[problem](name)}</p>}
    </div>
  );
}
