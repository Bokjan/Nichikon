import { render } from '@testing-library/react';
import { expect, it } from 'vitest';
import { hourAt } from './hour';
import { placesOf } from './places';
import { Sky } from './Sky';

/** A card of the usual width that is not high, where some stars are close to where the moon goes down. */
const LOW = placesOf({
  ...{ width: 430, pad: 16, ground: 340, depth: 57 },
  texts: { top: 71, right: 175, bottom: 141 },
});

it('lets the stars around the moon come back one by one while it goes', () => {
  const sky = (minute: number) => {
    const hour = hourAt(Date.parse('2026-12-17T23:25:00+09:00') + minute * 60_000, 'Asia/Tokyo');
    return (
      <svg aria-hidden="true">
        <Sky id="" places={LOW} hour={hour} sunshine={0} />
      </svg>
    );
  };
  const { container, rerender } = render(sky(0));
  const counts = Array.from({ length: 50 }, (_, minute) => {
    rerender(sky(minute));
    return container.innerHTML.match(/h0/g)?.length ?? 0;
  });
  const more = counts.slice(1).map((count, index) => count - (counts[index] ?? 0));
  expect((counts.at(-1) ?? 0) - (counts[0] ?? 0)).toBeGreaterThan(1);
  expect(more.every((count) => count === 0 || count === 1)).toBe(true);
});
