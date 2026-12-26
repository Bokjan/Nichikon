import { memo } from 'react';
import { type Places, round, round3 } from './places';
import styles from './Scene.module.css';

/** Hills and the roofs of others, which show how high the house is. */
export const Neighbourhood = memo(function Neighbourhood({ places }: { places: Places }) {
  const { house, isTall, room } = places;
  const { width, ground } = room;
  const k = house.scale;
  // Across in parts of the card, and up from the ground in the units of the house.
  const x = (part: number) => round(width * part);
  const y = (up: number) => round(ground - up * k);
  const down = `V${ground}H0Z`;
  return (
    <>
      {isTall && (
        <path
          className={styles.farthest}
          d={`M0 ${y(148)}C${x(0.05)} ${y(158)} ${x(0.08)} ${y(152)} ${x(0.13)} ${y(132)}S${x(0.2)} ${y(112)} ${x(0.26)} ${y(116)}S${x(0.45)} ${y(140)} ${x(0.6)} ${y(150)}S${x(0.74)} ${y(176)} ${x(0.79)} ${y(168)}S${x(0.88)} ${y(116)} ${x(0.93)} ${y(114)}S${x(0.98)} ${y(122)} ${width} ${y(126)}${down}`}
        />
      )}
      <path
        className={styles.far}
        d={`M0 ${y(92)}C${x(0.12)} ${y(118)} ${x(0.2)} ${y(122)} ${x(0.34)} ${y(98)}S${x(0.62)} ${y(84)} ${x(0.74)} ${y(112)}S${x(0.92)} ${y(126)} ${width} ${y(104)}${down}`}
      />
      <path
        className={styles.hill}
        d={`M0 ${y(66)}C${x(0.1)} ${y(70)} ${x(0.2)} ${y(92)} ${x(0.36)} ${y(78)}S${x(0.7)} ${y(54)} ${x(0.84)} ${y(74)}S${x(0.96)} ${y(88)} ${width} ${y(86)}${down}`}
      />
      <g transform={`translate(0 ${ground})`} className={styles.town}>
        {/* Behind the pole, and behind the battery. */}
        <path transform={`scale(${round3(k)})`} d={roofOf(-20, 62, 34, 18, 20)} />
        <path
          transform={`translate(${width}) scale(${round3(k)})`}
          d={roofOf(-78, 96, 36, 19, 24)}
        />
      </g>
    </>
  );
});

/** A house with a hipped roof, whose eaves are 5 wider than its walls. */
const roofOf = (left: number, width: number, wall: number, rise: number, inset: number) =>
  `M${left} 0V${-wall}h-5l${inset} ${-rise}h${width - 2 * inset + 10}l${inset} ${rise}h-5V0Z`;
