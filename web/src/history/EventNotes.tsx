import type { Periods } from '../api/client';
import type { Part } from '../energy/update';
import styles from './EventNotes.module.css';

interface Props {
  notes: readonly string[];
  /** Whether some time is hatched. */
  hasMissing: boolean;
  /** Of which kinds there were too many to list all of them. */
  truncated: Periods['truncated'];
  /** What is not there now. */
  lacking: readonly string[];
}

/** What the charts cannot show of the marks and of the other period, in words. */
export function lackingIn(
  events: Part<Periods> | null,
  other: Part<unknown> | null,
  otherName: string | undefined,
): string[] {
  return [
    ...(events?.hasFailed
      ? ['モード、出力抑制、異常、欠測の印を取得できません。自動でもう一度試します。']
      : []),
    ...(otherName !== undefined && other !== null && other.value === null
      ? [
          other.hasFailed
            ? `${otherName}の値を取得できません。自動でもう一度試します。`
            : `${otherName}の値を読み込んでいます…`,
        ]
      : []),
  ];
}

/** What the marks behind and below the charts are about. Only what is there. */
export function EventNotes({ notes, hasMissing, truncated, lacking }: Props) {
  return (
    <>
      {hasMissing && (
        <p className={styles.note}>
          <span className={styles.missing} aria-hidden="true" />
          測定が途切れていた時間です。
        </p>
      )}
      {[...lacking, ...notes].map((note) => (
        <p key={note} className={styles.note}>
          {note}
        </p>
      ))}
      {truncated.length > 0 && (
        <p className={styles.note}>
          件数が多いため、印は新しいものだけです。短い期間ではすべて表示します。
        </p>
      )}
    </>
  );
}
