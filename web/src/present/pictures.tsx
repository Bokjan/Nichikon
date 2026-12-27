import type { ReactNode } from 'react';
import type { LiveState, Reading, Weather } from '../api/client';
import { type Code, laterCode, presentCode } from './code';
import { Flow } from './Flow';
import type { Highest } from './highest';

export interface PictureProps {
  /** `null` before the first one. Then everything is in its place, but without values. */
  reading: Reading | null;
  /** Without movement and full colours, because the values are not those of the present. */
  isStale: boolean;
  /** The home was without the grid when the state last came. With old values, nobody knows whether it still is. */
  isIslanded: boolean;
  /** The present minute by the clock of the server, and where the clocks of the home are. */
  minute: number;
  timeZone: string;
  /** Of today. The same object as long as nothing changes in it, as the next one. */
  highest: Highest;
  /** `null` as long as nothing is known. Only the scenery shows it. */
  weather: Weather | null;
  /** On a dashboard. */
  large?: Large;
}

/** What only a dashboard shows in the picture as well. On other screens, the battery has a card of its own. */
export interface Large {
  readonly estimate: LiveState['estimate'];
}

/** A way to show where the power flows. All of them say the same, and have the same words for screen readers. */
export interface Picture {
  /** What is stored in the browser. */
  readonly id: string;
  readonly name: string;
  /** What is special about it, in a sentence. */
  readonly about: string;
  /** What it looks like, in 64 x 48. */
  readonly sketch: ReactNode;
  /** It goes to the edges of the card, behind the title and the button. */
  readonly isBehindTitle?: boolean;
  /** It shows the weather, which is only asked for then. */
  readonly hasWeather?: boolean;
  /** Not much is left of it where the system chooses the colours. */
  readonly needsColors?: boolean;
  readonly code: Code;
}

/** In the order in which they are offered. The first one is shown as long as nothing else has been chosen. */
export const PICTURES: readonly [Picture, ...Picture[]] = [
  {
    id: 'standard',
    name: '標準',
    about: '家を中心に、太陽光・系統・蓄電池との電力のやりとりを線で表します。',
    sketch: (
      <>
        <path d="M32 15v6M20 26h5M32 31v5" stroke="var(--border-control)" />
        <circle cx="32" cy="8" r="6" fill="var(--solar)" />
        <circle cx="13" cy="26" r="6" fill="var(--grid)" />
        <circle cx="32" cy="26" r="6" fill="var(--house)" />
        <circle cx="32" cy="42" r="5" fill="var(--battery)" />
      </>
    ),
    code: presentCode(Flow),
  },
  {
    id: 'merged',
    name: '合流',
    about: '上が電力の出どころ、下が行き先です。帯の幅で割合を表します。',
    sketch: (
      <>
        <path d="M4 2C4 11 8 11 8 20H23C23 11 16 11 16 2" fill="var(--discharged)" />
        <path d="M24 2C24 11 24 11 24 20H46C46 11 40 11 40 2" fill="var(--solar)" />
        <path d="M51 2C51 11 47 11 47 20H56C56 11 57 11 57 2" fill="var(--grid)" />
        <path d="M8 20h48v8H8z" fill="var(--border-control)" />
        <path d="M5 46C5 37 8 37 8 28H20C20 37 15 37 15 46" fill="var(--battery)" />
        <path d="M24 46C24 37 21 37 21 28H43C43 37 41 37 41 46" fill="var(--house)" />
        <path d="M48 46C48 37 44 37 44 28H56C56 37 59 37 59 46" fill="var(--sold)" />
      </>
    ),
    code: laterCode(() => import('./Merged')),
  },
  {
    id: 'scene',
    name: '風景',
    about: '家の風景の中に電力の流れを表します。空の様子は、時刻や天気をもとにした目安です。',
    sketch: (
      <>
        <path d="M0 0h64v35H0z" fill="var(--grid)" fillOpacity="0.3" />
        <circle cx="49" cy="10" r="5.5" fill="var(--solar)" />
        <path d="M12 21 21 12H39L48 21z" fill="var(--text-muted)" />
        <path d="M16 21h28v14H16z" fill="var(--card)" />
        <path d="M21 25h8v6h-8zM34 25h6v10h-6z" fill="var(--solar)" fillOpacity="0.6" />
        <path d="M16 35.5h28" stroke="var(--house)" />
        <path d="M6 36v7H22V37" stroke="var(--grid)" />
        <path d="M58 36v7H38V37" stroke="var(--battery)" />
      </>
    ),
    isBehindTitle: true,
    hasWeather: true,
    needsColors: true,
    code: laterCode(() => import('./scene/Scene')),
  },
];

/** Something that is not known, such as one of a newer version, is the first one. */
export const pictureOf = (id: string | null): Picture =>
  PICTURES.find((picture) => picture.id === id) ?? PICTURES[0];
