import { leftAt, PLOT, visiblePart, widthOf } from './geometry';
import styles from './Marks.module.css';
import { type Lane, type Mark, visibleOf } from './markTypes';
import { partOf, type Span } from './span';

/** Height of a lane in rem. */
const LANE_HEIGHT = 1.25;

export const lanesHeight = (lanes: readonly Lane[]) => lanes.length * LANE_HEIGHT;

interface MarksProps {
  marks: readonly Mark[];
  view: Span;
  isFirst: boolean;
  /** Room around the plot, in rem. */
  top?: number;
  bottom: number;
  left?: number;
}

/** What lies behind the lines or bars of a chart. What it means is said in words as well. */
export function Marks({ marks, view, isFirst, top = PLOT.top, bottom, left }: MarksProps) {
  const here = marks.filter(({ isInFirst }) => isFirst || !isInFirst);
  return (['missing', 'tint', 'change'] as const).flatMap((look) =>
    visibleOf(
      here.filter((mark) => mark.look === look),
      view,
    ).map((mark) => (
      <span
        key={`${look} ${mark.from}`}
        className={styles.mark}
        data-look={look}
        style={{ ...placeOf(mark, view, left), top: `${top}rem`, bottom: `${bottom}rem` }}
      />
    )),
  );
}

function placeOf(span: Span, view: Span, left?: number) {
  const { from, width } = visiblePart(partOf(view, span.from), partOf(view, span.to));
  return { left: leftAt(from, left), width: widthOf(Math.max(width, 0), left) };
}

/** Rows below the charts, on the same axis. */
export function Lanes({
  lanes,
  view,
  left,
}: {
  lanes: readonly Lane[];
  view: Span;
  left?: number;
}) {
  return (
    <div className={styles.lanes} aria-hidden="true">
      {lanes.map(({ name, items }) => (
        <div key={name} className={styles.lane}>
          <span className={styles.name}>{name}</span>
          <span
            className={styles.track}
            style={{ left: leftAt(0, left), width: widthOf(1, left) }}
          />
          {visibleOf(items, view).map((item) => (
            <span
              key={item.from}
              className={styles.item}
              data-look={item.look}
              style={placeOf(item, view, left)}
            >
              {item.text && <span className={styles.text}>{item.text}</span>}
            </span>
          ))}
        </div>
      ))}
    </div>
  );
}
