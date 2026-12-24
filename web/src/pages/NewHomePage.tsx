import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { Link, useNavigate } from 'react-router';
import { type Site, take } from '../api/client';
import { ApiError, isTemporary } from '../api/errors';
import { useSites } from '../layout/Layout';
import { useSession } from '../session/context';
import { NameForm } from '../settings/NameForm';
import { TIME_ZONES } from '../settings/timeZones';
import styles from './AccountPage.module.css';
import form from './Form.module.css';
import { Heading } from './Heading';

/** Adds a home. After that, the steps of the installation follow. */
export function NewHomePage() {
  const { api } = useSession();
  const queries = useQueryClient();
  const navigate = useNavigate();
  const sites = useSites();
  // The name for which there was no answer. The home may have been added all the same, and could not be
  // deleted if a second one was added under another name.
  const [lost, setLost] = useState<string | null>(null);
  const added = sites.find(({ name, role }) => name === lost && role === 'owner');
  const save = async (name: string, data: FormData) => {
    const timezone = String(data.get('timezone'));
    let site: Site;
    try {
      site = await take(api.POST('/api/v1/sites', { body: { name, timezone } }));
    } catch (error) {
      // It may have been added all the same.
      if (isTemporary(error)) {
        setLost(name);
        void queries.invalidateQueries({ queryKey: ['sites'] });
      } else if (!(error instanceof ApiError && error.code === 'name_taken')) {
        setLost(null);
      }
      throw error;
    }
    // An answer that is under way does not have it yet.
    await queries.cancelQueries({ queryKey: ['sites'] });
    queries.setQueryData<Site[]>(['sites'], (sites = []) => [...sites, site]);
    navigate(`/sites/${site.id}/settings/setup`, { replace: true });
  };
  return (
    <div className={styles.page}>
      <Heading title="家を追加" className={styles.title} />
      <p>
        追加した人が、その家の所有者になります。続けて、測定値を送るプログラム（collector）を家で動かす手順を案内します。
      </p>
      <NameForm
        label="家の名前"
        hint="例：自宅、実家。家を見られる人全員に表示されます。あとから変更できます。"
        labels={['追加して次へ', '追加しています…']}
        doubt="追加できたかどうかは分かりません。家の一覧を確かめてから、もう一度お試しください。"
        instead={
          added && (
            <p>
              「{added.name}」は、先ほどの操作で追加できています（応答が届きませんでした）。
              <Link to={`/sites/${added.id}/settings/setup`}>「{added.name}」の準備に進む</Link>
            </p>
          )
        }
        save={save}
      >
        <label className={form.field}>
          タイムゾーン
          <select name="timezone" defaultValue={TIME_ZONES[0]?.name} aria-describedby="zone-hint">
            {TIME_ZONES.map(({ name, label }) => (
              <option key={name} value={name}>
                {label}
              </option>
            ))}
          </select>
          <span id="zone-hint" className={form.hint}>
            1&nbsp;日の区切りを決めます。家を追加した後は変更できません。
          </span>
        </label>
      </NameForm>
    </div>
  );
}
