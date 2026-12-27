import { useParams } from 'react-router';
import { person } from '../format';
import { findSite } from '../layout/sites';
import { useSession } from '../session/context';
import { Message } from '../ui/Message';

export function NotFoundPage() {
  return (
    <Message
      title="ページが見つかりません"
      text="アドレスが間違っているか、ページがなくなった可能性があります。"
      action={{ label: '最初の画面へ', run: '/' }}
    />
  );
}

/**
 * Does not say whether the home exists, because the server does not either. Only somebody who has just seen
 * it learns that the sharing has ended, possibly while they were looking.
 */
export function SiteNotFoundPage() {
  const { id } = useParams();
  // Not at an address that never was that of the home, such as `/sites/01`.
  const seen = findSite([...useSession().seenSites.values()], id);
  if (seen?.role === 'viewer') {
    return (
      <Message
        title={`「${seen.name}」の共有が終了しました`}
        text={`この住まいのデータは、もう見られません。もう一度見るには、${seen.shared_by ? person(seen.shared_by) : '所有者'}からの招待が必要です。`}
        action={{ label: '最初の画面へ', run: '/' }}
      />
    );
  }
  return (
    <Message
      title="住まいが見つかりません"
      text="アドレスが間違っているか、共有が解除された可能性があります。"
      action={{ label: '最初の画面へ', run: '/' }}
    />
  );
}
