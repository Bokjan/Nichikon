import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { Link, useNavigate } from 'react-router';
import { type Site, take } from '../api/client';
import { ApiError, isTemporary } from '../api/errors';
import { useSites } from '../layout/Layout';
import { useSession } from '../session/context';
import { NameForm } from '../settings/NameForm';
import { JAPAN } from '../settings/timeZone';
import { Page } from '../ui/Page';
import { Section } from '../ui/Section';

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
  const save = async (name: string) => {
    let site: Site;
    try {
      site = await take(api.POST('/api/v1/sites', { body: { name, timezone: JAPAN } }));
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
    <Page title="住まいを追加" back={{ to: '/account', label: 'アカウント' }}>
      <p>
        追加すると、あなたが所有者になります。続けて、コレクター（住まいの中で蓄電システムの値を読み取るプログラム）を動かす手順を案内します。
      </p>
      <Section>
        <NameForm
          label="住まいの名前"
          hint="例：自宅、実家。共有した相手にも表示されます。あとから変更できます。"
          labels={['追加して次へ', '追加しています…']}
          doubt="追加できたか確認できませんでした。住まいの一覧を見てから、もう一度お試しください。"
          instead={
            added && (
              <p>
                「{added.name}」は、先ほどの操作で追加されています。
                <Link to={`/sites/${added.id}/settings/setup`}>「{added.name}」の準備に進む</Link>
              </p>
            )
          }
          save={save}
        />
      </Section>
    </Page>
  );
}
