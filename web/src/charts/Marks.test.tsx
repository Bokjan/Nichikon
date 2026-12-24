import { render } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { Lanes, Marks } from './Marks';
import { type Mark, visibleOf } from './markTypes';

const mark = (look: Mark['look'], from: number, to = from): Mark => ({ look, from, to });
const DAY = { from: 0, to: 1440 };

describe('what is visible', () => {
  it('ends with the axis', () => {
    const marks = [mark('tint', 0, 10), mark('tint', 100, 200), mark('tint', 900, 1000)];
    expect(visibleOf(marks, { from: 50, to: 800 })).toEqual([marks[1]]);
    expect(visibleOf(marks, { from: 5, to: 150 })).toEqual(marks.slice(0, 2));
  });

  it('is one where nobody could see the difference, and more after zooming', () => {
    const clouds = [mark('tint', 600, 601), mark('tint', 603, 604), mark('tint', 700, 710)];
    expect(visibleOf(clouds, DAY)).toEqual([mark('tint', 600, 604), clouds[2]]);
    expect(visibleOf(clouds, { from: 590, to: 720 })).toEqual(clouds);
  });

  it('keeps what is something else', () => {
    const items = [
      { ...mark('tint', 0, 100), text: 'A' },
      { ...mark('tint', 100, 200), text: 'B' },
    ];
    expect(visibleOf(items, DAY)).toHaveLength(2);
    // Each change is one, however soon the next one comes.
    expect(visibleOf([mark('change', 5), mark('change', 6)], DAY)).toHaveLength(2);
  });

  it('stays as long as the longer one of two that overlap', () => {
    expect(visibleOf([mark('tint', 0, 500), mark('tint', 100, 200)], DAY)).toEqual([
      mark('tint', 0, 500),
    ]);
  });
});

it('marks only the first chart with what is only about it', () => {
  const marks = [mark('missing', 1, 2), { ...mark('tint', 3, 4), isInFirst: true }];
  const looks = (isFirst: boolean) => {
    const { container } = render(<Marks {...{ marks, isFirst }} view={DAY} bottom={0.5} />);
    return [...container.querySelectorAll('[data-look]')].map((e) => e.getAttribute('data-look'));
  };
  expect([looks(true), looks(false)]).toEqual([['missing', 'tint'], ['missing']]);
});

it('has a row for each sort, with its name', () => {
  const { container } = render(
    <Lanes
      view={DAY}
      lanes={[
        { name: 'モード', items: [{ look: 'part', text: '売電', from: -100, to: 720 }] },
        { name: '異常', items: [{ look: 'high', from: 720, to: 721 }] },
      ]}
    />,
  );
  expect(container.textContent).toBe('モード売電異常');
  expect(container.querySelector('[aria-hidden]')).not.toBeNull();
  const item = container.querySelector<HTMLElement>('[data-look=part]');
  // What began before the axis begins with it.
  expect(item?.style.width).toContain('50%');
});
