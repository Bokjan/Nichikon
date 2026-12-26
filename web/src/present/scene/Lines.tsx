import { type CSSProperties, useRef } from 'react';
import type { Reading } from '../../api/client';
import { batteryStream, gridStream, NO_POWERS, type Stream, thickness } from '../../energy/streams';
import { isFlowing, usedPower } from '../../format';
import { useSmooth } from '../useSmooth';
import { depthsOf, type Places, round } from './places';
import styles from './Scene.module.css';

/** In the units of the house: where the lines enter it, beside its middle, and where its walls are. */
const ENTRY = 62;
const WALLS = { left: -104, width: 204 };
/** From the tip of an arrow to its line, which ends within it: less than the length of the smallest arrow. */
const TIP = 9;

/** Between two marks on a line, and how far they go in a second. */
const APART = 42;
const SPEED = 24;

/** Wider than in the other pictures, since here a line is short and has much around it. Without a flow it stays thin. */
const widthOf = (watts: number | null) =>
  isFlowing(watts) ? 6 + 0.6 * thickness(watts) : thickness(watts);

const WIDTHS = ['--grid-width', '--used-width', '--battery-width'];

interface Props {
  places: Places;
  reading: Reading | null;
  isStale: boolean;
  /** There is no grid, and nothing can come from it. */
  isOff: boolean;
}

/**
 * The grid, the house and the battery are joined below the ground, where nothing is in the way. The names below say
 * the same. How wide a line is follows the power without React, and is no part of its path: so whatever moves along it
 * just goes on.
 */
export function Lines({ places, reading, isStale, isOff }: Props) {
  const { room, scale, house, pole, battery } = places;
  const { grid_power_w, house_power_w, battery_power_w } = reading ?? NO_POWERS;
  const used = usedPower(house_power_w);
  const { strip } = depthsOf(places);
  const inHouse = (x: number) => house.x + x * house.scale;
  const lines = useRef<SVGSVGElement>(null);
  useSmooth([grid_power_w, used, battery_power_w].map(widthOf), (widths) => {
    for (const [index, name] of WIDTHS.entries()) {
      lines.current?.style.setProperty(name, String(round(widths[index] ?? 0)));
    }
  });
  return (
    <svg
      ref={lines}
      className={styles.lines}
      viewBox={`0 0 ${round(room.width)} ${round(room.depth)}`}
      style={{ '--scale': round(scale * 100) / 100, '--strip': strip } as CSSProperties}
      aria-hidden="true"
    >
      <Line
        of="grid"
        from={pole.x}
        to={inHouse(-ENTRY)}
        stream={gridStream(grid_power_w)}
        isKnown={grid_power_w !== null}
        {...{ places, isStale, isOff }}
      />
      <Line
        of="battery"
        from={battery.x}
        to={inHouse(ENTRY)}
        stream={batteryStream(battery_power_w)}
        isKnown={battery_power_w !== null}
        {...{ places, isStale }}
      />
      {used !== null && (
        <g className={styles.line} data-of="used" data-idle={!isFlowing(used) || undefined}>
          {/* The foundation, and the way from it to its name. */}
          <path
            className={styles.foundation}
            d={`M${round(inHouse(WALLS.left))} 0h${round(WALLS.width * house.scale)}v1H${round(inHouse(WALLS.left))}z`}
          />
          <path
            className={styles.lead}
            d={`M${round(house.x)} ${strip}V${round(room.depth - 2)}`}
          />
        </g>
      )}
    </svg>
  );
}

interface LineProps {
  of: 'grid' | 'battery';
  /** Across: where it comes out of the ground, and where it enters the house. */
  from: number;
  to: number;
  stream: Stream;
  /** Otherwise there is no line, since a thin one says that nothing flows. */
  isKnown: boolean;
  places: Places;
  isStale: boolean;
  isOff?: boolean;
}

/** From one place above it down, across and up again. */
function Line({ of, from, to, stream, isKnown, places, isStale, isOff }: LineProps) {
  const { scale } = places;
  const { strip, line } = depthsOf(places);
  const { place, direction } = stream;
  const isFlowing = direction !== 'none';
  const end = direction === 'to_house' ? to : from;
  const turn = Math.min(10 * scale, (line - strip) * 0.7);
  const across = Math.sign(to - from) * turn;
  const top = (x: number) => round(strip + (isFlowing && x === end ? TIP * scale : 0));
  const [a, b, bottom] = [round(from), round(to), round(line - turn)];
  const path = `M${a} ${top(from)}V${bottom}Q${a} ${line} ${round(from + across)} ${line}H${round(to - across)}Q${b} ${line} ${b} ${bottom}V${top(to)}`;
  return (
    <g
      className={styles.line}
      data-of={of}
      data-color={place}
      data-unknown={!isKnown || undefined}
      data-idle={!isFlowing || undefined}
      data-off={isOff || undefined}
    >
      <path className={styles.shaft} d={path} />
      {/* One wide and high, with its tip at (0, 0). */}
      <path
        className={styles.head}
        d="M0 0 0.5 1h-1z"
        style={{ '--x': `${round(end)}px`, '--y': `${strip}px` } as CSSProperties}
      />
      {isFlowing && !isStale && (
        <Marks
          y={line}
          // Along the level part, from its end that the power comes from.
          {...(end === to
            ? { from: from + across, to: to - across }
            : { from: to - across, to: from + across })}
        />
      )}
    </g>
  );
}

/**
 * Small arrows that go along a line, one after the other, so that its direction can be seen at a glance. They come and
 * go where it is level. Only their position and opacity change, for which nothing has to be painted. Without movement
 * they stand on it.
 */
function Marks({ from, to, y }: { from: number; to: number; y: number }) {
  const way = Math.abs(to - from);
  const count = Math.max(1, Math.round(way / APART));
  const seconds = Math.max(way, APART) / SPEED;
  return Array.from({ length: count }, (_, index) => (
    // biome-ignore lint/suspicious/noArrayIndexKey: they only differ in their order
    <g key={index} transform={`translate(${round(from)} ${y})`}>
      <g
        className={styles.moving}
        style={
          {
            '--way': `${round(to - from)}px`,
            '--place': (index + 0.5) / count,
            '--sense': Math.sign(to - from),
            '--time': `${round(seconds)}s`,
            '--delay': `${round((-index * seconds) / count)}s`,
          } as CSSProperties
        }
      >
        {/* As high as the line is wide would be 1. */}
        <path className={styles.mark} d="M-.52-.52 0 0-.52.52H-.16L.36 0-.16-.52z" />
      </g>
    </g>
  ));
}
