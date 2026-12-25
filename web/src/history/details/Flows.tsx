import type { Summary } from '../../api/client';
import type { Part as Fetched } from '../../energy/update';
import { withUnit } from '../../format';
import styles from './Details.module.css';
import { Loading } from './parts';
import { destinationOf, type Split, sourceOf } from './split';

/** Where the generated energy went, and where the used energy came from. */
export function Flows({ summary }: { summary: Fetched<Summary> }) {
  if (!summary.value) return <Loading hasFailed={summary.hasFailed} height={12} />;
  const { energy } = summary.value;
  return (
    <>
      <Divided
        place="solar"
        name="発電"
        split={destinationOf(energy)}
        {...{ own: '家で使った分', gridPlace: 'sold', grid: '売電', share: '自家消費率' }}
      />
      <Divided
        place="house"
        name="消費"
        split={sourceOf(energy)}
        {...{ own: '自給分', gridPlace: 'grid', grid: '買電', share: '自給率' }}
      />
      <p className={styles.note}>
        「家で使った分」には、蓄電池への充電と、変換で失われた分も含まれます。「自給分」は、太陽光と蓄電池でまかなった分です。
      </p>
    </>
  );
}

interface Props {
  place: 'solar' | 'house';
  name: string;
  split: Split;
  /** How the two parts are called, and the share of the first one. */
  own: string;
  gridPlace: 'grid' | 'sold';
  grid: string;
  share: string;
}

const PROBLEMS: Record<NonNullable<Split['problem']>, (name: string) => string> = {
  unknown: (name) => `${name}の内訳は分かりません。`,
  nothing: (name) => `${name}はありませんでした。`,
  more_sold: () => '売電が発電を上回ったため、内訳を表示できません。',
  more_bought: () => '蓄電池への充電などで、買電が消費を上回りました。',
};

/** An amount as a bar of two parts. The one of the grid has the colour of what was bought or sold. */
function Divided({ place, name, split, own, gridPlace, grid, share }: Props) {
  const { total, parts, problem } = split;
  const rows = parts && [
    { ...parts.own, place, name: own, about: `（${share}）` },
    { ...parts.grid, place: gridPlace, name: grid, about: '' },
  ];
  return (
    <div className={styles.divided}>
      <h4 className={styles.whole}>
        {name} <span className={styles.value}>{withUnit(total, 'kWh')}</span>
      </h4>
      {rows && (
        <>
          <div className={styles.parts} aria-hidden="true">
            {rows.map(
              ({ name, place, percent }) =>
                percent > 0 && <span key={name} data-place={place} style={{ flexGrow: percent }} />,
            )}
          </div>
          <ul className={styles.keys}>
            {rows.map(({ name, place, amount, share, about }) => (
              <li key={name} data-place={place}>
                <span className={styles.key}>{name}</span> <strong>{share}</strong>
                {about} <span className={styles.amount}>{withUnit(amount, 'kWh')}</span>
              </li>
            ))}
          </ul>
        </>
      )}
      {problem !== null && <p className={styles.note}>{PROBLEMS[problem](name)}</p>}
    </div>
  );
}
