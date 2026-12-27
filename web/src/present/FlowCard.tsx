import { memo } from 'react';
import type { Reading, Weather } from '../api/client';
import { modeText, periodText } from '../energy/streams';
import { sideBySide } from '../format';
import { ErrorBoundary } from '../pages/ErrorBoundary';
import ui from '../ui/ui.module.css';
import { Fading } from './Fading';
import { Flow } from './Flow';
import styles from './FlowCard.module.css';
import { PictureChoice } from './PictureChoice';
import type { PictureProps } from './pictures';
import { coverOf } from './scene/cover';
import { usePicture } from './usePicture';

/** 「電力の流れ」 as the picture that was chosen, with the mode of the device above it. */
export const FlowCard = memo(function FlowCard(
  props: PictureProps & {
    /** Where it goes. */
    className?: string | undefined;
  },
) {
  const { className, ...rest } = props;
  const { reading, isStale, weather, large } = rest;
  // Also when values come again, as after the connection was lost, and at the latest a minute later.
  const picture = usePicture(`${isStale} ${rest.minute}`);
  const { shown, Show } = picture;
  return (
    <section
      aria-labelledby="flow"
      className={`${ui.card} ${styles.card} ${className ?? ''}`}
      data-large={large !== undefined || undefined}
      data-behind={shown.isBehindTitle}
    >
      <div className={styles.head} data-stale={isStale || undefined}>
        <h2 id="flow" className={`${ui.title} ${styles.title}`}>
          電力の流れ
        </h2>
        <Mode reading={reading} />
        {shown.hasWeather && !isStale && <Credit weather={weather} />}
        <PictureChoice {...picture} />
      </div>
      {/* If it has a mistake, there is still the first one, and nothing of the weather is needed. */}
      <ErrorBoundary
        key={shown.id}
        fallback={<Flow {...rest} />}
        onError={() => shown.code.setBroken(true)}
      >
        {Show ? <Show {...rest} /> : <div className={styles.coming} data-picture={shown.id} />}
      </ErrorBoundary>
    </section>
  );
});

/** Who the weather is from, if it is from others. They ask for a link beside it. */
function Credit({ weather }: { weather: Weather | null }) {
  const isTheirs = weather?.source === 'forecast' && coverOf(weather) !== null;
  return (
    <Fading isShown={isTheirs} className={styles.credit}>
      <a href="https://open-meteo.com/" target="_blank" rel="noopener noreferrer">
        天気：Open-Meteo
      </a>
    </Fading>
  );
}

function Mode({ reading }: { reading: Reading | null }) {
  const { operation_mode = null, schedule = null } = reading ?? {};
  const mode = modeText(operation_mode);
  return (
    <>
      <p className={styles.mode}>
        {mode && (
          <>
            <span className={ui.hidden}>運転モード</span> {mode}
          </>
        )}
      </p>
      <div className={styles.schedule}>
        {schedule && (
          <>
            <p>{sideBySide('充電', periodText(schedule.charge_start, schedule.charge_stop))}</p>
            <p>
              {sideBySide('放電', periodText(schedule.discharge_start, schedule.discharge_stop))}
            </p>
          </>
        )}
      </div>
    </>
  );
}
