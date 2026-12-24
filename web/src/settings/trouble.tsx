import type { ReactNode } from 'react';
import { tight } from '../format';
import type { System } from './command';

interface Trouble {
  /** A part of what is on the screen of the computer, word for word. A test looks for it in the programs. */
  readonly said: string;
  readonly help: ReactNode;
  /** All of them by default. */
  readonly systems?: readonly System[];
}

const OFFLINE = 'コンピューターがインターネットにつながっているか確認してください。';
const DAMAGED =
  'ダウンロードしたファイルが壊れているため、何も変更していません。しばらくしてから、もう一度実行してください。';

/** What can go wrong when a collector is installed, in the order in which it can happen. */
export const TROUBLES: readonly Trouble[] = [
  {
    said: 'curl: command not found',
    help: (
      <>
        curl が入っていません。Raspberry Pi OS、Debian、Ubuntu では、
        <code>sudo apt install curl</code> で入れてから、もう一度実行してください。
      </>
    ),
    systems: ['linux'],
  },
  {
    said: 'curl: (6) Could not resolve host',
    help: OFFLINE,
    systems: ['linux', 'macos'],
  },
  {
    // Of PowerShell 5.1. The rest of the message is in the language of the computer.
    said: 'irm :',
    help: OFFLINE,
    systems: ['windows'],
  },
  {
    // The same of PowerShell 7.
    said: 'Invoke-RestMethod:',
    help: OFFLINE,
    systems: ['windows'],
  },
  {
    said: 'the collector needs a 64-bit system',
    help: `${tight(32, 'ビット')}版の OS では動きません。${tight(64, 'ビット')}版の OS に入れ替えてください。`,
    systems: ['linux'],
  },
  {
    said: 'no collector for a Mac with an Intel processor',
    help: 'Intel プロセッサーの Mac には対応していません。別のコンピューターを使ってください。',
    systems: ['macos'],
  },
  {
    said: 'This needs the rights of an administrator',
    help: 'ウィンドウを閉じて、「ターミナル（管理者）」を開き直してください。',
    systems: ['windows'],
  },
  {
    said: 'Cannot download',
    help: OFFLINE,
    systems: ['windows'],
  },
  {
    said: 'cannot download',
    help: OFFLINE,
    systems: ['linux', 'macos'],
  },
  {
    said: 'The checksum of',
    help: DAMAGED,
    systems: ['windows'],
  },
  {
    said: 'the checksum of',
    help: DAMAGED,
    systems: ['linux', 'macos'],
  },
  {
    said: 'this computer does not run programs in',
    help: (
      <>
        一時フォルダーのプログラムを実行できない設定です。コマンドの「| sh」を「|
        TMPDIR=&quot;$HOME&quot; sh」に替えて、もう一度実行してください。
      </>
    ),
    systems: ['linux'],
  },
  {
    said: 'this computer does not use systemd',
    help: 'systemd のない Linux には対応していません。Raspberry Pi OS、Debian、Ubuntu などを使ってください。',
    systems: ['linux'],
  },
  {
    said: 'this needs systemd',
    help: 'OS のバージョンが古すぎます。OS を新しいバージョンにしてから、もう一度実行してください。',
    systems: ['linux'],
  },
  {
    said: 'this is not a credential',
    help: '認証情報を正しく貼り付けられていません。もう一度コピーし、同じコマンドを実行して、貼り付け直してください。',
  },
  {
    said: 'the server refused the credential',
    help: '認証情報が違うか、失効しています。同じコマンドをもう一度実行して、貼り付け直してください。画面を閉じた場合は、発行し直してください。',
  },
  {
    said: 'another program on this computer uses the UDP port',
    help: '同じコンピューターで、ECHONET Lite を使う別のソフト（Home Assistant など）が動いています。そのソフトを止めると、自動で動き始めます。',
  },
  {
    said: 'no connection so far',
    help: (
      <>
        コレクターを動かしているコンピューターで {window.location.origin}
        &nbsp;を開けることと、時計が合っていることを確認してください。つながると、自動で動き始めます。
      </>
    ),
  },
];
