import { render } from '@testing-library/react';
import { expect, it } from 'vitest';
import { inWords, type Reading, Readout, roomFor } from './parts';

const READINGS: Reading[] = [
  {
    time: '9:59',
    rows: [
      { place: 'house', name: '消費', value: '0.40 kW', most: '1.90' },
      { place: 'grid', name: '買電', value: '1.20 kW' },
    ],
  },
  {
    time: '10:00',
    rows: [
      { place: 'house', name: '消費', value: '10.50 kW' },
      { place: 'grid', name: '売電', value: '－' },
    ],
  },
  { time: '10:01', rows: [] },
];

/** The texts for which there is room, column by column. */
function reserved(container: HTMLElement) {
  const rows = [...container.querySelectorAll('tr')].filter((row) =>
    row.querySelector('[class*=_room_]'),
  );
  return rows.map((row) => [...row.children].map((cell) => cell.getAttribute('data-text')));
}

it('has the same room beside each place, for the widest of all', () => {
  const room = roomFor(READINGS);
  const all = READINGS.map((reading) => {
    const { container, unmount } = render(<Readout {...reading} room={room} />);
    const [columns, times] = [
      reserved(container),
      [...container.querySelectorAll('div[data-text]')].map((e) => e.getAttribute('data-text')),
    ];
    unmount();
    return { columns, times };
  });
  expect(all[0]).toEqual({
    // All digits are equally wide.
    times: ['0:00', '00:00'],
    columns: [
      ['消費', '最大 0.00', '0.00 kW'],
      ['買電', null, '00.00 kW'],
      ['売電', null, '－'],
    ],
  });
  expect(all[1]).toEqual(all[0]);
  expect(all[2]).toEqual(all[0]);
});

it('has the unit only at the value, but says it', () => {
  const [reading] = READINGS;
  if (!reading) throw new Error('missing');
  const { container } = render(<Readout {...reading} room={roomFor(READINGS)} />);
  const [row] = container.querySelectorAll('tr');
  expect([...(row?.children ?? [])].map((cell) => cell.textContent)).toEqual([
    '消費',
    '最大 1.90',
    '0.40 kW',
  ]);
  expect(reading.rows.map((row) => inWords(row).replaceAll('\u00a0', ' '))).toEqual([
    '消費 0.40 kW（最大 1.90 kW）',
    '買電 1.20 kW',
  ]);
});

it('keeps the line and the column of another period', () => {
  const [first, second] = READINGS;
  if (!first || !second) throw new Error('missing');
  const compared = {
    ...first,
    rows: first.rows.map((row) => ({ ...row, other: '2.00 kW' })),
    otherTime: '前日：9:59',
  };
  const { container } = render(<Readout {...second} room={roomFor([compared, second])} />);
  expect([...container.querySelectorAll('p')].map((e) => e.textContent)).toEqual([
    '10:00',
    '\u00a0',
  ]);
  const [row] = container.querySelectorAll('tr');
  expect(row?.lastElementChild?.textContent).toBe('－');
});
