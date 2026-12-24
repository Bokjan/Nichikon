import { useQueryClient } from '@tanstack/react-query';
import { type Site, take } from '../api/client';
import { useSession } from '../session/context';
import { Page } from '../ui/Page';
import { Section } from '../ui/Section';
import { useDone } from './Done';
import { NameForm } from './NameForm';
import { backTo } from './SettingsFrame';

/** 「住まいの名前」 in the settings. */
export function HomeName({ site }: { site: Site }) {
  const { api } = useSession();
  const queries = useQueryClient();
  const { done, say } = useDone();
  const save = async (name: string) => {
    const path = { id: site.id };
    const renamed = await take(
      api.PATCH('/api/v1/sites/{id}', { params: { path }, body: { name } }),
    );
    await queries.cancelQueries({ queryKey: ['sites'] });
    queries.setQueryData<Site[]>(['sites'], (sites) =>
      sites?.map((other) => (other.id === site.id ? renamed : other)),
    );
    say(`名前を「${renamed.name}」に変更しました。`);
    void queries.invalidateQueries({ queryKey: ['settings', site.id] });
  };
  return (
    <Page title="住まいの名前" of={site.name} back={backTo(site)}>
      {done}
      <Section>
        <NameForm
          // A new name from elsewhere replaces what is in the field.
          key={site.name}
          label="名前"
          hint="共有している相手にも表示されます。"
          initial={site.name}
          labels={['名前を変更', '変更しています…']}
          save={save}
        />
      </Section>
    </Page>
  );
}
