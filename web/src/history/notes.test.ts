import { describe, expect, it } from 'vitest';
import type { EnergyItem, Power, Summary } from '../api/client';
import { DOUBTS, type Doubt } from '../energy/doubts';
import { energyOf, powerOf, summaryOf } from '../test/server';
import { type Mark, marksOf, notesOn, shortMomentText } from './notes';
import { type Kind, periodOf } from './period';
import { hourNames } from './Table';

const TOKYO = 'Asia/Tokyo';
const DAY = '2026-12-10';
const LATER = Date.parse('2026-12-24T03:00:00Z');
/** 0:00 of that day in Japan, and minutes after it. */
const at = (minutes: number) =>
  new Date(Date.parse('2026-12-09T15:00:00Z') + minutes * 60_000).toISOString();
const COMPLETE = { pv_wh: 100, house_wh: 100, bought_wh: 0, sold_wh: 0, samples: 1440 };

describe('the notes on the totals', () => {
  interface Given {
    energy?: Partial<EnergyItem>;
    summary?: Partial<Summary>;
    power?: Partial<Power> | null;
    firstDay?: string | null;
    kind?: Kind;
    asked?: number;
    when?: (doubt: Doubt) => string | null;
  }
  const notes = (given: Given) => {
    const { energy, summary, power = {}, firstDay = null, kind = 'day', asked = LATER } = given;
    const { when = () => null } = given;
    const period = periodOf(kind, DAY);
    const all = { ...COMPLETE, energy_until: at(1440), ...energy };
    return notesOn(summaryOf(energyOf(DAY, all), summary), {
      period,
      power: power && powerOf(DAY, { pv_power_w: [1, 1], ...power }),
      firstDay,
      timeZone: TOKYO,
      asked,
      when,
    });
  };

  it('are mostly not needed', () => {
    expect(notes({})).toEqual([]);
    expect(notes({ power: null })).toEqual([]);
    // Three minutes make no difference that could be seen.
    expect(notes({ energy: { gap_from: at(-3), energy_until: at(1437) } })).toEqual([]);
  });

  it('say from when the energy is, with the year if it is another one', () => {
    expect(notes({ energy: { gap_from: at(-4) } })).toEqual([
      '測定が途切れていたため、12月9日（水） 23:56 からこの日の最初の測定までの分もすべて含まれています。',
    ]);
    const lastYear = notes({ energy: { gap_from: '2025-12-31T10:00:00Z' }, kind: 'week' });
    expect(lastYear[0]).toContain('2025年12月31日（水） 19:00 からこの週の');
  });

  it('say since when the energy is if nothing is known from before', () => {
    const pv_power_w = [...new Array(545).fill(null), 1];
    expect(notes({ power: { pv_power_w } })).toEqual([
      '9:05 に測定を始めたため、それより前の分は含まれていません。',
    ]);
    const coarse = { pv_power_w: [null, null, 1], step_s: 3600 };
    expect(notes({ power: coarse, kind: 'week' })).toEqual([
      '12月10日（木） 2:00 ごろに測定を始めたため、それより前の分は含まれていません。',
    ]);
    // The energy of a gap is there, from its beginning on.
    expect(notes({ power: { pv_power_w }, energy: { gap_from: at(-1) } })).toEqual([]);
  });

  describe('of a month, for which there is no power', () => {
    /** From the 1st of December on. */
    const month = (expected_samples: number, change: Given = {}) =>
      notes({
        ...{ kind: 'month', power: null, firstDay: '2026-12-10' },
        ...change,
        summary: { expected_samples },
        energy: {
          start: '2026-11-30T15:00:00Z',
          end: '2026-12-31T15:00:00Z',
          energy_until: '2026-12-24T03:00:00Z',
          ...change.energy,
        },
      });
    /** From its start up to the moment of the answer. */
    const ALL = 23.5 * 1440;

    it('say on which day the readings began, by how many the server expects', () => {
      expect(month(ALL - 9 * 1440)).toEqual([
        '12月10日（木）に測定を始めたため、それより前の分は含まれていません。',
      ]);
      expect(month(ALL)).toEqual([]);
      expect(month(ALL - 3)).toEqual([]);
      expect(month(ALL - 4)).toHaveLength(1);
      // As long as nobody knows the day, there is nothing to say.
      expect(month(ALL - 9 * 1440, { firstDay: null })).toEqual([]);
    });

    it('do not take a gap at the start for the beginning', () => {
      const energy = { gap_from: '2026-11-30T14:59:00Z' };
      expect(month(ALL - 9 * 1440, { energy })).toEqual([]);
    });

    it('do not say of all of the time that it has a beginning', () => {
      expect(month(1440, { kind: 'all' })).toEqual([]);
    });
  });

  it('say up to when the energy is', () => {
    expect(notes({ energy: { energy_until: at(1436) } })).toEqual([
      '測定が途切れたため、12月10日（木） 23:56 より後の分は含まれていません。',
    ]);
    // As long as the day goes on, the time at which the server was asked counts.
    const asked = Date.parse(at(600));
    expect(notes({ energy: { energy_until: at(597) }, asked })).toEqual([]);
    expect(notes({ energy: { energy_until: at(596) }, asked })).toHaveLength(1);
  });

  it('say so if energy was lost because the device was replaced', () => {
    expect(notes({ energy: { device_replaced: true } })).toEqual([DOUBTS.replaced]);
  });

  it('say on which day that was, if it is known', () => {
    const energy = { device_replaced: true, resets: 1 };
    const when = (doubt: Doubt) => (doubt === 'replaced' ? '24日' : null);
    expect(notes({ energy, when, kind: 'month' })).toEqual([
      expect.stringMatching(/^24日に機器を交換したため、/),
      DOUBTS.reset,
    ]);
  });

  it('say of longer periods only what is about the totals, and only if it is true', () => {
    const month = (energy: Partial<EnergyItem> = {}) =>
      notes({ summary: { is_partial: true }, energy, kind: 'month' }).at(-1);
    const included = '測定が途切れた時間がありますが、その間の電力量も合計に含まれています。';
    const end = { end: '2026-12-31T15:00:00Z' };
    const all = { ...end, energy_until: end.end };
    expect(month(all)).toBe(included);
    expect(month(end)).toContain('より後の分は含まれていません');
    expect(month({ ...all, device_replaced: true })).toBe(DOUBTS.replaced);
    expect(month({ ...all, resets: 1 })).toBe(DOUBTS.reset);
  });

  it('say so if values are wrong or missing', () => {
    expect(notes({ energy: { resets: 1 } })).toEqual([DOUBTS.reset]);
    expect(notes({ energy: { implausible: 1 } })).toEqual([DOUBTS.unreliable]);
    expect(notes({ summary: { is_partial: true } })[0]).toContain('途切れた時間があります');
  });

  it('say nothing about totals that are not there', () => {
    const nothing = { pv_wh: null, house_wh: null, bought_wh: null, sold_wh: null };
    const summary = { is_partial: true };
    expect(notes({ energy: { ...nothing, resets: 1, energy_until: null }, summary })).toEqual([]);
  });
});

describe('a time', () => {
  const text = (minutes: number, kind: Kind) =>
    shortMomentText(Date.parse(at(minutes)), TOKYO, periodOf(kind, DAY));

  it('has its date, unless it is of the day that is shown', () => {
    expect(text(576, 'day')).toBe('9:36');
    expect(text(1440 + 576, 'day')).toBe('12月11日（金） 9:36');
    expect(text(576, 'week')).toBe('12月10日（木） 9:36');
  });
});

describe('the marks of the rows', () => {
  const EMPTY = { pv_wh: null, house_wh: null, bought_wh: null, sold_wh: null, samples: 0 };
  const marks = (changes: Partial<EnergyItem>[], now = LATER, isNew = false): Mark[][] =>
    marksOf(
      changes.map((change, hour) => ({
        ...energyOf(DAY, {
          ...COMPLETE,
          samples: 60,
          energy_until: at(hour * 60 + 60),
          ...change,
        }),
        start: at(hour * 60),
        end: at(hour * 60 + 60),
      })),
      now,
      isNew,
    ).map((marks) => [...marks]);

  it('are where a gap takes energy from one row to another', () => {
    const gap = [{ energy_until: at(20), samples: 20 }, EMPTY, { gap_from: at(20), samples: 10 }];
    expect(marks([...gap, {}])).toEqual([['lacks_end'], [], ['includes_gap'], []]);
  });

  it('are not needed for a gap within a row, or for a few minutes', () => {
    expect(marks([{}, { samples: 20 }, {}])).toEqual([[], [], []]);
    expect(marks([{ energy_until: at(57) }, { gap_from: at(57) }])).toEqual([[], []]);
  });

  it('are where the energy of a gap is lost, because the device is another one', () => {
    const adjacent = [
      { energy_until: at(20), samples: 20 },
      { samples: 30, device_replaced: true },
    ];
    expect(marks(adjacent)).toEqual([['lacks_end'], ['replaced']]);
    // Also if it was replaced within a single row, or if a day before it ended just in time.
    expect(marks([{ samples: 40, device_replaced: true }, {}])).toEqual([['replaced'], []]);
    expect(marks([EMPTY, { samples: 30, device_replaced: true }])).toEqual([[], ['replaced']]);
  });

  it('are where the first readings of all begin', () => {
    expect(marks([EMPTY, { samples: 30 }, {}])).toEqual([[], ['lacks_start'], []]);
    // It began with the hour.
    expect(marks([EMPTY, {}])).toEqual([[], []]);
  });

  it('are at the first row as well if there was nothing before it', () => {
    expect(marks([{ samples: 30 }, {}])).toEqual([[], []]);
    expect(marks([{ samples: 30 }, {}], LATER, true)).toEqual([['lacks_start'], []]);
    expect(marks([{}, {}], LATER, true)).toEqual([[], []]);
    // The device can have been replaced on the same day, or later in the same month or year.
    const replaced = { samples: 30, device_replaced: true };
    expect(marks([replaced, {}], LATER, true)).toEqual([['lacks_start', 'replaced'], []]);
    expect(marks([EMPTY, replaced], LATER, true)[1]).toEqual(['lacks_start', 'replaced']);
    // Only the first readings of all are a beginning.
    expect(marks([{}, { samples: 30 }], LATER, true)).toEqual([[], []]);
  });

  it('do not take the rest of the present hour for a gap', () => {
    const now = Date.parse(at(90));
    expect(marks([{}, { energy_until: at(88), samples: 29 }], now)).toEqual([[], []]);
    expect(marks([{}, { energy_until: at(80), samples: 21 }], now)).toEqual([[], ['lacks_end']]);
  });

  it('are where something could not be read', () => {
    expect(marks([{ resets: 1 }, { implausible: 1 }])).toEqual([['reset'], ['unreliable']]);
  });
});

describe('the names of the hours', () => {
  const names = (start: string, count: number, timeZone: string, minutes = 60) =>
    hourNames(
      Array.from({ length: count }, (_, index) => ({
        ...energyOf(DAY),
        start: new Date(Date.parse(start) + index * minutes * 60_000).toISOString(),
      })),
      timeZone,
    );

  it('are those of the home, on any day', () => {
    expect(names('2026-12-09T15:00:00Z', 24, TOKYO).slice(-2)).toEqual(['22時', '23時']);
    expect(names('2026-03-28T23:00:00Z', 4, 'Europe/Berlin')).toEqual(['0時', '1時', '3時', '4時']);
    expect(names('2026-10-24T22:00:00Z', 5, 'Europe/Berlin')).toEqual([
      '0時',
      '1時',
      '2時',
      '2時（2 回目）',
      '3時',
    ]);
  });

  it('have minutes if they do not begin with an hour', () => {
    expect(names('2026-04-04T14:30:00Z', 2, 'Australia/Lord_Howe', 30)).toEqual([
      '1:30',
      '1:30（2 回目）',
    ]);
  });

  it('say that they are in UTC if this browser does not know better', () => {
    expect(names('2026-12-09T15:00:00Z', 1, 'Mars/Olympus')).toEqual(['15:00 UTC']);
  });
});
