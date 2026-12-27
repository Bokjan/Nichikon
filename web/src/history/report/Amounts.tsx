import { Link } from 'react-router';
import type { EnergyItem } from '../../api/client';
import { AMOUNTS } from '../../energy/columns';
import { destinationOf, type Part, sourceOf } from '../../energy/split';
import { formatEnergy, NONE, partsOf, withUnit } from '../../format';
import { PLACE_ICONS } from '../../layout/icons';
import { Badge } from '../../ui/Badge';
import ui from '../../ui/ui.module.css';
import { ABOUT_PARTS, PROBLEMS } from '../details/Flows';
import { notesOn } from '../notes';
import { addressOf, KINDS } from '../period';
import { whereIn } from '../rows';
import amountStyles from './Amounts.module.css';
import { type Content, sideOfOther } from './content';
import { NotesBelow } from './parts';
import styles from './Report.module.css';
import { columnsOf, notesOnWhole, yearAgoName } from './statements';

/** The energy of the period, and beside it, that of others. Everything about it is written out, also for paper. */
export function Amounts({ data, site, limits, period, summary, rows, whole }: Content) {
  const { kind } = period;
  const unit = kind === 'month' ? 'day' : 'month';
  const { self } = KINDS[kind];
  const others = [
    ...(data.previous ? [{ ...data.previous, name: '前月' }] : []),
    ...(data.yearAgo ? [{ ...data.yearAgo, name: yearAgoName(period) }] : []),
  ];
  const { columns, notes: reasons } = columnsOf(
    { self, whole },
    others.map((other) => ({ ...other, side: sideOfOther(other, limits) })),
  );
  const notes = [
    ...notesOn(summary, {
      ...{ period, power: null, firstDay: limits.first, timeZone: site.timezone },
      asked: data.summary.time ?? 0,
      when: whereIn(rows, unit),
    }),
    ...notesOnWhole(whole, self),
  ];
  const { year, month } = partsOf(period.from);
  const lacking = others.filter(({ days }) => days.hasFailed);
  return (
    <section aria-labelledby="amounts" className={ui.card}>
      <div className={ui.head}>
        <h2 id="amounts" className={ui.title}>
          電力量
          {notes.length > 0 && <span aria-hidden="true">＊</span>}
        </h2>
        {summary.is_partial && <Badge>一部欠測</Badge>}
        <p className={`${ui.remark} ${styles.aside}`}>kWh</p>
      </div>
      <table className={amountStyles.amounts}>
        <thead>
          <tr>
            <td />
            <th scope="col">{kind === 'month' ? withUnit(month, '月') : withUnit(year, '年')}</th>
            {columns.map((column) => (
              <th key={column.name} scope="col">
                <Link to={addressOf(site.id, { kind, date: column.period.from })}>
                  {column.name}
                </Link>
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {AMOUNTS.map(({ place, name, of }, index) => {
            const Icon = PLACE_ICONS[place];
            return (
              <tr key={name}>
                <th scope="row" data-place={place}>
                  <Icon />
                  {name}
                </th>
                <td>{formatEnergy(of(summary.energy))}</td>
                {columns.map((column) => (
                  <td key={column.name}>{column.values[index]}</td>
                ))}
              </tr>
            );
          })}
        </tbody>
      </table>
      <NotesBelow notes={notes} sign="＊" />
      <NotesBelow notes={reasons} sign="※" />
      {lacking.map(({ name }) => (
        <p key={name} className={styles.note}>
          {name}の値を取得できません。自動でもう一度試します。
        </p>
      ))}
    </section>
  );
}

/** Where the generated energy went, and where the used energy came from. */
export function Division({ energy }: { energy: EnergyItem }) {
  const [generated, used] = [destinationOf(energy), sourceOf(energy)];
  const { parts, kept } = generated;
  return (
    <section aria-labelledby="division" className={ui.card}>
      <div className={ui.head}>
        <h2 id="division" className={ui.title}>
          発電と消費の内訳
        </h2>
      </div>
      <Divided
        name="発電"
        split={generated}
        rows={
          parts && [
            { place: 'solar', name: '直接使った分', part: kept?.direct ?? null },
            { place: 'battery', name: '充電', part: kept?.charged ?? null },
            { place: 'sold', name: '売電', part: parts.grid },
          ]
        }
      />
      <Divided
        name="消費"
        split={used}
        rows={
          used.parts && [
            { place: 'house', name: '自給分', part: used.parts.own },
            { place: 'grid', name: '買電', part: used.parts.grid },
          ]
        }
      />
      <p className={styles.note}>{ABOUT_PARTS}</p>
    </section>
  );
}

interface DividedProps {
  name: string;
  split: { readonly total: string; readonly problem: keyof typeof PROBLEMS | null };
  rows:
    | readonly {
        readonly place: 'solar' | 'battery' | 'sold' | 'house' | 'grid';
        readonly name: string;
        /** `null` if it is not known. */
        readonly part: Part | null;
      }[]
    | null;
}

function Divided({ name, split: { total, problem }, rows }: DividedProps) {
  const known = rows?.reduce((sum, { part }) => sum + (part?.percent ?? 0), 0) ?? 0;
  const hasUnknown = rows?.some(({ part }) => part === null) && known < 100;
  return (
    <div className={amountStyles.divided}>
      <h3>
        {name} <strong>{withUnit(total, 'kWh')}</strong>
      </h3>
      {rows && (
        <>
          <div className={amountStyles.parts} aria-hidden="true">
            {hasUnknown && <span data-unknown style={{ flexGrow: 100 - known }} />}
            {rows.map(
              ({ name, place, part }) =>
                part !== null &&
                part.percent > 0 && (
                  <span key={name} data-place={place} style={{ flexGrow: part.percent }} />
                ),
            )}
          </div>
          <dl className={amountStyles.keys}>
            {rows.map(({ name, place, part }) => (
              <div key={name}>
                <dt data-place={place}>{name}</dt>
                <dd>{part ? withUnit(part.amount, 'kWh') : ''}</dd>
                <dd>{part?.share ?? NONE}</dd>
              </div>
            ))}
          </dl>
        </>
      )}
      {problem !== null && <p className={styles.note}>{PROBLEMS[problem](name)}</p>}
    </div>
  );
}
