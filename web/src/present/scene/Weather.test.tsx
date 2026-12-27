import { render } from '@testing-library/react';
import { expect, it } from 'vitest';
import { placesOf, type Room, USUAL_ROOM } from './places';
import { Clouds } from './Weather';

const PHONE: Room = {
  ...{ width: 362, pad: 16, ground: 316, depth: 44 },
  texts: { top: 72, right: 145, bottom: 150 },
};

const show = (room: Room, clouds: number) => (
  <Clouds
    id="a"
    places={placesOf(room)}
    cover={{ clouds, falling: null }}
    sun={{ x: 200, y: 100 }}
    fromSun={1}
    sunshine={0.5}
  />
);

it.each([20, 30, 50, 60])('no cloud of a wide card is left on a phone with %i %%', (clouds) => {
  // As at the beginning, when the card has not been measured yet.
  const { container, rerender } = render(show(USUAL_ROOM, clouds));
  const all = (selector: string) => [...container.querySelectorAll(selector)];
  const wide = all('[class*=_cloud_]');
  expect(wide).not.toHaveLength(0);
  rerender(show(PHONE, clouds));
  expect(all('[class*=_cloud_]')).not.toHaveLength(0);
  // None of them has become one of the others, which can be there with another cover.
  expect(wide.filter((cloud) => cloud.isConnected)).toHaveLength(0);
  expect(all('[data-gone]')).toHaveLength(0);
  // It was known before, so none comes slowly either.
  expect(all('[class*=_fading_]:not([data-first])')).toHaveLength(0);
});
