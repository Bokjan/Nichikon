import type { EnergyItem } from '../api/client';

/** What makes an amount of energy less than what has really flowed. */
export type Doubt = 'replaced' | 'reset' | 'unreliable';

export const DOUBTS: Record<Doubt, string> = {
  replaced:
    '機器を交換したため、前の機器の最後の測定から新しい機器の最初の測定までの分は含まれていません。',
  reset: '機器の積算値が途中でリセットされたため、実際より少ない場合があります。',
  unreliable: '正しく読み取れなかった値があるため、実際より少ない場合があります。',
};

/** The same for a single row or bar. What follows from it is said beside the totals. */
export const SHORT_DOUBTS: Record<Doubt, string> = {
  replaced: '機器を交換しました。',
  reset: '機器の積算値が途中でリセットされました。',
  unreliable: '正しく読み取れなかった値があります。',
};

/** What tells whether there is a doubt. */
export type Doubtful = Pick<EnergyItem, 'device_replaced' | 'resets' | 'implausible'>;

/** For totals and for each row alike, and the same on every screen. */
export function doubtsOf({ device_replaced, resets, implausible }: Doubtful): Doubt[] {
  const doubts: Doubt[] = [];
  if (device_replaced) doubts.push('replaced');
  if (resets > 0) doubts.push('reset');
  if (implausible > 0) doubts.push('unreliable');
  return doubts;
}
