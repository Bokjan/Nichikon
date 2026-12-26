import { type ReactNode, type RefObject, useRef } from 'react';
import { NO_POWERS } from '../energy/streams';
import { formatPower, isFlowing, NONE } from '../format';
import { PLACE_ICONS } from '../layout/icons';
import { Badge } from '../ui/Badge';
import {
  EDGES,
  type End,
  edgesOf,
  isKnown,
  outlineOf,
  sourcesOf,
  targetsOf,
  totalOf,
  widthOf,
} from './bands';
import { BatteryFacts, MostToday } from './beside';
import styles from './Merged.module.css';
import { PictureWords } from './PictureWords';
import type { PictureProps } from './pictures';
import { useSmooth } from './useSmooth';

/**
 * What comes in from above flows together in the middle and out of it again below, as bands that are as wide as
 * their share. Like the first picture, it does not claim which part goes where, because nothing measures that.
 */
export default function Merged({ reading, isStale, highest, large }: PictureProps) {
  const powers = reading ?? NO_POWERS;
  const [sources, targets] = [sourcesOf(powers), targetsOf(powers)];
  const total = totalOf(sources, targets);
  // Then nothing leads to the middle or away from it.
  const isEmpty = !isKnown(sources) && !isKnown(targets);
  const above = useRef<HTMLDivElement>(null);
  const below = useRef<HTMLDivElement>(null);
  const middle = useRef<HTMLParagraphElement>(null);
  const width = widthOf(sources, targets);
  const edges = [width, ...edgesOf(sources, width), ...edgesOf(targets, width)];
  useSmooth(edges, ([width = 0, ...edges]) => {
    const half = sources.length * EDGES;
    drawBands(above.current, edges.slice(0, half), true);
    drawBands(below.current, edges.slice(half), false);
    middle.current?.style.setProperty('--beside', `${(100 - width) / 2}%`);
  });
  return (
    <div
      className={styles.whole}
      data-stale={isStale || undefined}
      data-large={large !== undefined || undefined}
    >
      <PictureWords reading={reading} highest={highest} />
      <div className={styles.picture} aria-hidden="true">
        <div className={styles.ends}>
          {sources.map((end) => (
            <Name key={end.name} {...end} isRestrained={reading?.output_restrained === true}>
              {end.place === 'solar' && <MostToday of="発電" watts={highest.solar} />}
            </Name>
          ))}
        </div>
        <Bands ref={above} ends={sources} isMoving={!isStale} side="above" />
        <p ref={middle} className={styles.middle} data-empty={isEmpty || undefined}>
          {total !== null && (
            <>
              <span className={styles.what}>合計</span>
              <span className={styles.number}>
                {total}
                <span className={styles.unit}>kW</span>
              </span>
            </>
          )}
          {isEmpty && NONE}
        </p>
        <Bands ref={below} ends={targets} isMoving={!isStale} side="below" />
        <div className={styles.ends}>
          {targets.map((end) => (
            <Name key={end.name} {...end}>
              {end.place === 'house' && <MostToday of="消費" watts={highest.house} />}
            </Name>
          ))}
        </div>
      </div>
      {large && (
        <div className={styles.foot}>
          <BatteryFacts
            reading={reading}
            estimate={large.estimate}
            isStale={isStale}
            shape="across"
          />
        </div>
      )}
    </div>
  );
}

interface NameProps extends End {
  isRestrained?: boolean;
  /** Below the number. */
  children?: ReactNode;
}

/** What a band stands for, and how much it is. */
function Name({ name, place, watts, isRestrained = false, children }: NameProps) {
  const Icon = PLACE_ICONS[place];
  return (
    <div className={styles.end} data-place={place} data-idle={!isFlowing(watts) || undefined}>
      <span className={styles.sign}>
        {/* In its place, so that nothing moves when it comes. */}
        {isRestrained && place === 'solar' ? <Badge>出力抑制中</Badge> : <Icon />}
      </span>
      <span className={styles.name}>{name}</span>
      <span className={styles.number}>
        {formatPower(watts)}
        {watts !== null && <span className={styles.unit}>kW</span>}
      </span>
      {children}
    </div>
  );
}

interface BandsProps {
  ref: RefObject<HTMLDivElement | null>;
  ends: readonly End[];
  isMoving: boolean;
  /** Of the middle. */
  side: 'above' | 'below';
}

/**
 * The bands of one side, whose outlines come from {@link drawBands}. Their movement is that of stripes that lie over
 * the whole field and are covered where there is no band. So only the position of a layer changes, for which nothing
 * has to be painted.
 */
function Bands({ ref, ends, isMoving, side }: BandsProps) {
  const field = { viewBox: '0 0 100 100', preserveAspectRatio: 'none' };
  return (
    <div
      ref={ref}
      className={styles.bands}
      data-side={side}
      data-moving={
        (isMoving && isKnown(ends) && ends.some(({ watts }) => isFlowing(watts))) || undefined
      }
    >
      <svg {...field} aria-hidden="true">
        {ends.map(({ place }) => (
          <path key={place} data-place={place} />
        ))}
      </svg>
      <span className={styles.stripes} />
      <svg {...field} aria-hidden="true">
        <path className={styles.around} fillRule="evenodd" />
      </svg>
    </div>
  );
}

function drawBands(field: HTMLElement | null, edges: readonly number[], isAbove: boolean) {
  const paths = [...(field?.querySelectorAll('path') ?? [])];
  const outlines = paths
    .slice(0, -1)
    .map((_, index) => outlineOf(edges.slice(index * EDGES, (index + 1) * EDGES), isAbove));
  const all = [...outlines, `M0 0H100V100H0Z${outlines.join('')}`];
  for (const [index, path] of paths.entries()) {
    const outline = all[index] ?? '';
    if (path.getAttribute('d') !== outline) path.setAttribute('d', outline);
  }
}
