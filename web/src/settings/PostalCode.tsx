import { useQueryClient } from '@tanstack/react-query';
import { type Site, take } from '../api/client';
import { messageFor } from '../api/messages';
import { withUnit } from '../format';
import { forgetWeather } from '../present/useWeather';
import { useSession } from '../session/context';
import { Page } from '../ui/Page';
import { Section } from '../ui/Section';
import ui from '../ui/ui.module.css';
import { useDone } from './Done';
import { FieldForm } from './FieldForm';
import { formatPostalCode, readPostalCode } from './postalCodeText';
import styles from './Settings.module.css';
import { backTo } from './SettingsFrame';
import { useAction } from './useAction';
import { postalCodeKey, usePostalCode } from './usePostalCode';

/** 「郵便番号」 in the settings: where the home is, for the weather and the sun in 「風景」. */
export function PostalCode({ site }: { site: Site }) {
  const { api } = useSession();
  const queries = useQueryClient();
  const { data: code, error } = usePostalCode(site);
  const { done, say } = useDone();
  const removal = useAction();
  const params = { path: { id: site.id } };

  /** Puts what is stored now in the place of what was, and has the weather asked for again. */
  const change = async (next: string | null, request: () => Promise<unknown>) => {
    try {
      await request();
    } finally {
      // Also after an error: the answer may have been lost, and the change not.
      forgetWeather(queries, site);
    }
    await queries.cancelQueries({ queryKey: postalCodeKey(site) });
    queries.setQueryData(postalCodeKey(site), next);
  };
  const save = async (postal_code: string) => {
    await change(postal_code, () =>
      take(api.PUT('/api/v1/sites/{id}/postal-code', { params, body: { postal_code } })),
    );
    say(`郵便番号を${formatPostalCode(postal_code)}に${code ? '変更' : '登録'}しました。`);
  };
  const remove = async () => {
    await change(null, () => take(api.DELETE('/api/v1/sites/{id}/postal-code', { params })));
    say('郵便番号を削除しました。');
  };

  return (
    <Page title="郵便番号" of={site.name} back={backTo(site)}>
      {done}
      <Section>
        <p>
          登録すると、「現在」の図「風景」に、お住まいの地域の天気と、日の出・日の入りに合わせた空を表示します。
        </p>
        <ul className={styles.points}>
          <li>天気は共有している相手にも表示されますが、郵便番号は表示されません。</li>
          <li>
            天気の提供元のOpen-Meteoに送るのは、おおよその場所だけです。郵便番号は送りません。
          </li>
          <li>登録しない場合は、発電の電力から雲の量を推測します。雨と雪は表示しません。</li>
        </ul>
        {code !== undefined ? (
          <FieldForm
            // What has been changed elsewhere replaces what is in the field.
            key={code}
            label="郵便番号"
            hint={`数字${withUnit(7, '桁')}。ハイフンは省略できます。`}
            initial={code ? formatPostalCode(code) : ''}
            inputMode="numeric"
            read={readPostalCode}
            wrong={['invalid_postal_code', 'unknown_postal_code']}
            labels={
              code ? ['郵便番号を変更', '変更しています…'] : ['郵便番号を登録', '登録しています…']
            }
            save={save}
          />
        ) : (
          error && (
            <p role="alert" className={ui.error}>
              登録されている郵便番号を確認できません。{messageFor(error)}
            </p>
          )
        )}
        {code && (
          <div>
            <p role="alert" className={ui.error}>
              {removal.error !== null && messageFor(removal.error)}
            </p>
            <button
              type="button"
              className={ui.action}
              disabled={removal.isPending}
              onClick={() => void removal.run(remove)}
            >
              {removal.isPending ? '削除しています…' : '郵便番号を削除'}
            </button>
          </div>
        )}
      </Section>
    </Page>
  );
}
