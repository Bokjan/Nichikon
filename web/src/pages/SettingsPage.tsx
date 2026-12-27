import { useParams } from 'react-router';
import type { Site, SiteSettings } from '../api/client';
import { formatMoment, withUnit } from '../format';
import { useMinute } from '../live/useMinute';
import { useVisible } from '../live/useVisible';
import { Notice } from '../present/Notice';
import { useSession } from '../session/context';
import { Collectors, collectorState } from '../settings/Collectors';
import { DeviceDetail, deviceState } from '../settings/DeviceDetail';
import { HomeName } from '../settings/HomeName';
import { PostalCode } from '../settings/PostalCode';
import { formatPostalCode } from '../settings/postalCodeText';
import { deviceProblem, PROBLEMS } from '../settings/progress';
import { SettingsFrame } from '../settings/SettingsFrame';
import { Sharing } from '../settings/Sharing';
import { zoneName } from '../settings/timeZone';
import { usePostalCode } from '../settings/usePostalCode';
import { useSharing } from '../settings/useSharing';
import { Page } from '../ui/Page';
import { FactRow, Group, LinkRow } from '../ui/Rows';
import { NotFoundPage } from './NotFoundPage';

const INTERVAL_MS = 5000;

/** 「設定」 of a home, for its owner: what is set, and a screen for each part of it. */
export function SettingsPage() {
  const { section } = useParams();
  return (
    <SettingsFrame intervalMs={INTERVAL_MS}>
      {(settings, updatedAt) => (
        <Settings section={section} settings={settings} updatedAt={updatedAt} />
      )}
    </SettingsFrame>
  );
}

interface Props {
  section: string | undefined;
  settings: SiteSettings;
  updatedAt: number;
}

function Settings({ section, settings, updatedAt }: Props) {
  const now = useMinute(useSession().clock, useVisible());
  // Each keeps what it has issued to itself, so that it is gone with the screen.
  switch (section) {
    case undefined:
      return <Overview settings={settings} now={now} />;
    case 'name':
      return <HomeName site={settings.site} />;
    case 'postal-code':
      return <PostalCode site={settings.site} />;
    case 'device':
      return <DeviceDetail settings={settings} now={now} />;
    case 'sharing':
      return <Sharing site={settings.site} now={now} />;
    case 'collector':
      return <Collectors settings={settings} updatedAt={updatedAt} now={now} />;
    default:
      return <NotFoundPage />;
  }
}

function Overview({ settings, now }: { settings: SiteSettings; now: number }) {
  const { site, device, has_reading } = settings;
  const path = `/sites/${site.id}/settings`;
  return (
    <Page title={`${site.name}の設定`}>
      <Notice
        kind="info"
        text={
          has_reading
            ? null
            : {
                title: 'まだ測定値がありません',
                link: { label: '準備の手順を続ける', to: 'setup' },
              }
        }
      />
      <Problem settings={settings} now={now} />
      <Group>
        <LinkRow to={`${path}/name`} label="住まいの名前" value={site.name} />
        <LinkRow
          to={`${path}/postal-code`}
          label="郵便番号"
          value={<PostalCodeState site={site} />}
        />
        <LinkRow
          to={`${path}/device`}
          label="蓄電システム"
          value={device ? deviceState(settings) : '未登録'}
        />
        <LinkRow to={`${path}/collector`} label="コレクター" value={collectorState(settings)} />
        <LinkRow to={`${path}/sharing`} label="共有" value={<SharingState settings={settings} />} />
        <FactRow
          label="タイムゾーン"
          remark={`${withUnit(1, '日')}の区切りに使うため、変更できません`}
          value={zoneName(site.timezone)}
        />
      </Group>
    </Page>
  );
}

/** What is wrong right now, in a few words. What to do about it is in the detail, beside the means for it. */
function Problem({ settings, now }: { settings: SiteSettings; now: number }) {
  const { site, credentials, refused_connection } = settings;
  const device = deviceProblem(settings);
  // A refusal is no problem while another collector works.
  const isOnline = credentials.some(({ connection }) => connection === 'online');
  const refusal = device || isOnline ? null : refused_connection;
  const problem = device ?? refusal?.reason;
  const link = device
    ? { label: '「蓄電システム」を開く', to: 'device' }
    : { label: '「コレクター」を開く', to: 'collector' };
  return (
    <Notice
      kind="warning"
      text={problem ? { title: PROBLEMS[problem].title, link } : null}
      asOf={refusal && formatMoment(refusal.at, site.timezone, now)}
    />
  );
}

function PostalCodeState({ site }: { site: Site }) {
  const { data: code, error } = usePostalCode(site);
  if (code === undefined) return error ? '確認できません' : null;
  return code === null ? '未登録' : formatPostalCode(code);
}

function SharingState({ settings }: { settings: SiteSettings }) {
  const { data, error } = useSharing(settings.site);
  if (!data) return error ? '確認できません' : null;
  const { viewers, invitations } = data;
  const people = viewers.length === 0 ? 'なし' : withUnit(viewers.length, '人');
  if (invitations.length === 0) return people;
  return `${people}（招待中${withUnit(invitations.length, '件')}）`;
}
