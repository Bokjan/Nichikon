import { JOINER } from '../noBreak';
import { Section } from '../ui/Section';
import styles from './LicencesPage.module.css';

interface Source {
  readonly name: string;
  readonly address: string;
  /** What of it is used here, and what has been done with it. Its licence asks for both. */
  readonly use: string;
  readonly licence: { readonly name: string; readonly address: string };
}

/** Without an end of the line after the hyphen. */
const OPEN_METEO = `Open-${JOINER}Meteo`;

const CC_BY = {
  name: 'CC BY 4.0',
  address: 'https://creativecommons.org/licenses/by/4.0/deed.ja',
} as const;

const SOURCES: readonly Source[] = [
  {
    name: 'Open-Meteo',
    address: 'https://open-meteo.com/',
    use: '「風景」に表示する天気。雨や雪の強さを段階に分けるなど、加工して使っています。',
    licence: CC_BY,
  },
  {
    name: '気象庁',
    address: 'https://www.jma.go.jp/',
    use: `${OPEN_METEO}の天気のもとになっている予報データ（数値予報モデルMSM）。${OPEN_METEO}とこのアプリで加工しています。`,
    licence: {
      name: '気象庁ホームページの利用規約',
      address: 'https://www.jma.go.jp/jma/kishou/info/coment.html',
    },
  },
  {
    name: 'GeoNames',
    address: 'https://www.geonames.org/',
    use: '郵便番号からおおよその場所を求めるための表。地名を除き、位置を大まかにするなど、加工して使っています。',
    licence: CC_BY,
  },
];

/** Data from others. That of libraries is in the text that the build collects. */
export function DataCredits() {
  return (
    <Section title="データの提供元">
      <ul className={styles.sources}>
        {SOURCES.map(({ name, address, use, licence }) => (
          <li key={name}>
            <Outside address={address}>{name}</Outside>
            <p>{use}</p>
            <p>
              ライセンス：<Outside address={licence.address}>{licence.name}</Outside>
            </p>
          </li>
        ))}
      </ul>
    </Section>
  );
}

/** Opens beside the app, since an installed one has no button that leads back, and does not say where from. */
const Outside = ({ address, children }: { address: string; children: string }) => (
  <a href={address} target="_blank" rel="noopener noreferrer">
    {children}
  </a>
);
