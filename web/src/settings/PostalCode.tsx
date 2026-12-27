import { useQueryClient } from '@tanstack/react-query';
import { type Site, take } from '../api/client';
import { messageFor } from '../api/messages';
import { withUnit } from '../format';
import { JOINER } from '../noBreak';
import { forgetWeather } from '../present/useWeather';
import { useSession } from '../session/context';
import form from '../ui/Form.module.css';
import { Page } from '../ui/Page';
import { Section } from '../ui/Section';
import ui from '../ui/ui.module.css';
import { useAction } from '../ui/useAction';
import { useDone } from './Done';
import { FieldForm } from './FieldForm';
import { formatPostalCode, readPostalCode } from './postalCodeText';
import styles from './Settings.module.css';
import { backTo } from './SettingsFrame';
import { postalCodeKey, usePostalCode } from './usePostalCode';

/* Neither is ever in two lines. */
const SUNSET = [...'日の入り'].join(JOINER);
const OPEN_METEO = `Open-${JOINER}Meteo`;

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
    } catch (error) {
      // The answer may have been lost, and the change not. What was typed stays unless another one is stored now.
      void queries.invalidateQueries({ queryKey: postalCodeKey(site) });
      throw error;
    } finally {
      forgetWeather(queries, site);
    }
    await queries.cancelQueries({ queryKey: postalCodeKey(site) });
    queries.setQueryData(postalCodeKey(site), next);
  };
  const save = async (postal_code: string) => {
    removal.setError(null);
    await change(postal_code, () =>
      take(api.PUT('/api/v1/sites/{id}/postal-code', { params, body: { postal_code } })),
    );
    const formatted = formatPostalCode(postal_code);
    say(code ? `郵便番号を${formatted}に変更しました。` : `郵便番号${formatted}を登録しました。`);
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
          {`登録すると、「現在」の図を「風景」にしたときの空が、住まいのある地域の天気予報と日の出・${SUNSET}に合わせて変わります。`}
        </p>
        <ul className={styles.points}>
          <li>共有している相手にも天気は表示されますが、郵便番号は表示されません。</li>
          <li>
            {`天気の提供元の${OPEN_METEO}に送るのは、おおよその場所だけです。郵便番号は送りません。`}
          </li>
          <li>
            登録していない場合は、日中の発電の状況から雲の量を推測します。推測できないときの雲と、雨や雪は表示しません。
          </li>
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
              郵便番号の登録状況を確認できません。{messageFor(error)}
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
              className={`${ui.action} ${form.submit}`}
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
