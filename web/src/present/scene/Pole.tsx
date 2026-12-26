import { memo } from 'react';
import { type Places, round, stand } from './places';
import styles from './Scene.module.css';

/** A pole of a residential street, with its cross-arms, its transformer and the wires along the street. */
export const Pole = memo(function Pole({ places, isOff }: { places: Places; isOff: boolean }) {
  const { pole, room } = places;
  const { width, ground } = room;
  const y = (up: number) => round(ground - up * pole.scale);
  // From the pole to both edges of the card. How far it sags follows from how far it goes.
  const wire = (aside: number, up: number, sag: number) => {
    const from = round(pole.x + aside * pole.scale);
    return (
      `M${from} ${y(up)}Q${round((from + width) / 2 + 40)} ${y(up - sag)} ${width} ${y(up - 14)}` +
      `M${from} ${y(up)}Q${round(from / 2)} ${y(up - 5)} 0 ${y(up - 4)}`
    );
  };
  return (
    <g className={styles.pole} data-off={isOff || undefined}>
      <path
        className={styles.wires}
        d={wire(-15, 171, 20) + wire(15, 171, 20) + wire(0, 150, 18)}
        strokeWidth={round(Math.max(0.8, 0.9 * pole.scale))}
      />
      <g transform={stand(places, pole)}>
        <path d="M-3.4 0-2-178H2L3.4 0Z" />
        {/* Cross-arms, what holds the wires, and the transformer. */}
        <path d="M-19-168h38v3h-38zM-14-150h28v2.6h-28z" />
        <path d="M-16.5-173h3v5h-3zM13.5-173h3v5h-3zM-1.5-183h3v6h-3z" />
        <path d="M1-134h5v2h-5zM1-123h5v2h-5zM5-138h10a1.5 1.5 0 0 1 1.5 1.5v17a1.5 1.5 0 0 1-1.5 1.5h-11z" />
      </g>
    </g>
  );
});
