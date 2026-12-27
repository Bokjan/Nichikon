import type { TestResult } from '../api/client';
import { messageFor } from '../api/messages';
import { withUnit } from '../format';
import { APP_NAME } from '../name';
import { BrowserError, type Device } from './device';

/** What is so, and what can be done about it. */
export function deviceText(device: Device): string {
  switch (device.kind) {
    case 'insecure':
      return '通知を使うには、「https://」で始まるアドレスで開いてください。';
    case 'home_screen':
      return `iPhoneとiPadでは、ホーム画面に追加した「${APP_NAME}」で通知を受け取れます（iOS・iPadOS ${withUnit('16.4', '以降')}）。追加したあと、そのアイコンから開いて、もう一度この画面でオンにしてください。`;
    case 'old_ios':
      return `通知を使うには、iOSまたはiPadOSを${withUnit('16.4', '以降')}に更新してください。`;
    case 'unsupported':
      return 'このブラウザでは、通知を使えません。最新のバージョンに更新するか、別のブラウザをお試しください。';
    case 'not_set_up':
      return 'このサーバーでは、通知を使えません。使えるようにするには、サーバーの管理者による設定が必要です。';
    case 'no_worker':
      return '通知の表示に必要なプログラムが、このブラウザで動いていません。プライベートブラウズを使っている場合は、通常のウィンドウで開いてください。';
    case 'denied':
      return 'ブラウザまたは端末の設定で、通知が許可されていません。設定で許可すると、ここでオンにできます。';
    case 'on':
      return 'この端末は、通知を受け取るように登録されています。';
    case 'off':
      return device.wasOn
        ? '前にオンにしましたが、今は通知を受け取れません。もう一度オンにしてください。'
        : `オンにすると、この端末で通知を受け取れます。${device.asks ? '最初に、ブラウザまたは端末が許可を求めます。' : ''}`;
    case 'unknown':
      return `${messageFor(device.error)}通知を受け取れるかどうかは、確認できていません。`;
  }
}

/** While the browser asks the user. Each has other words on its buttons. */
export const ASKING = '確認が表示されたら、通知を許可してください。';

/** Why it could not be turned on. */
export function troubleText(error: unknown): string {
  if (!(error instanceof BrowserError)) return messageFor(error);
  return {
    not_allowed: '通知が許可されなかったため、オンにできませんでした。',
    no_service:
      'ブラウザの通知サービスに登録できませんでした。通信環境を確認するか、別のブラウザをお試しください。',
  }[error.reason];
}

/** What has become of a test. That the push service has taken it does not mean that it arrives. */
export const TEST_RESULTS: Record<Exclude<TestResult, 'ended'>, string> = {
  accepted:
    'テスト通知を送りました。しばらく待っても表示されない場合は、端末の設定で通知が許可されているか、おやすみモードや集中モードになっていないかを確認してください。',
  busy: '通知サービスが混み合っているため、送れませんでした。少し待ってからお試しください。',
  refused:
    '通知サービスが受け付けなかったため、送れませんでした。続く場合は、サーバーの管理者に知らせてください。',
  unreachable:
    'サーバーから通知サービスに接続できないため、送れませんでした。少し待ってからお試しください。',
};

/** The push service did not know this browser any more, and it has been registered anew. */
export const RENEWED =
  '登録が切れていたため、登録し直しました。もう一度テスト通知を送ってください。';
