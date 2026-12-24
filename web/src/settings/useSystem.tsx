import { useState } from 'react';
import { Segments } from '../ui/Segments';
import type { System } from './command';

const SYSTEMS = [
  { value: 'linux', name: 'Linux' },
  { value: 'macos', name: 'macOS' },
  { value: 'windows', name: 'Windows' },
] as const satisfies readonly { value: System; name: string }[];

/** Until the page is closed, so that nobody has to choose it at every step. */
let latest: System = 'linux';

/** The system of the computer for the collector, which can be another one than this, and the choice of it. */
export function useSystem() {
  const [system, setSystem] = useState(latest);
  const choice = (
    <Segments
      legend="コレクターを動かすコンピューターの OS"
      options={SYSTEMS}
      value={system}
      onChoose={(value) => {
        latest = value;
        setSystem(value);
      }}
    />
  );
  return { system, choice };
}
