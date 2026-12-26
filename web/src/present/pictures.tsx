import { type ComponentType, lazy, type ReactNode } from 'react';
import type { LiveState, Reading } from '../api/client';
import { Flow } from './Flow';
import type { Highest } from './highest';

export interface PictureProps {
  /** `null` before the first one. Then everything is in its place, but without values. */
  reading: Reading | null;
  /** Without movement and full colours, because the values are not those of the present. */
  isStale: boolean;
  /** On a dashboard. The same object as long as nothing changes in it. */
  large?: Large;
}

/** What a dashboard shows in the picture as well. On other screens, the battery has a card of its own. */
export interface Large {
  readonly highest: Highest;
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
  readonly Show: ComponentType<PictureProps>;
  /** Fetches its code, unless that is there from the beginning. */
  readonly load?: () => Promise<unknown>;
}

const loadMerged = () => import('./Merged');

/** In the order in which they are offered. The first one is shown as long as nothing else has been chosen. */
export const PICTURES: readonly [Picture, ...Picture[]] = [
  {
    id: 'standard',
    name: '標準',
    about: '家を中心に、太陽光・系統・蓄電池との流れを線で表します。',
    sketch: (
      <>
        <path d="M32 15v6M20 26h5M32 31v5" stroke="var(--border-control)" />
        <circle cx="32" cy="8" r="6" fill="var(--solar)" />
        <circle cx="13" cy="26" r="6" fill="var(--grid)" />
        <circle cx="32" cy="26" r="6" fill="var(--house)" />
        <circle cx="32" cy="42" r="5" fill="var(--battery)" />
      </>
    ),
    Show: Flow,
  },
  {
    id: 'merged',
    name: '合流',
    about: '上から入る電力が中央で合わさり、下へ分かれます。帯の幅は電力の割合です。',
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
    Show: lazy(loadMerged),
    load: loadMerged,
  },
];

/** Something that is not known, such as one of a newer version, is the first one. */
export const pictureOf = (id: string | null): Picture =>
  PICTURES.find((picture) => picture.id === id) ?? PICTURES[0];
