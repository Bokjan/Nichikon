import { Navigate } from 'react-router';
import { useSites } from '../layout/Layout';
import { firstSite } from '../layout/sites';
import { Message } from '../ui/Message';

/** `/` leads to the home that was used last. */
export function HomePage() {
  const site = firstSite(useSites());
  if (site) return <Navigate to={`/sites/${site.id}`} replace />;
  return (
    <Message
      title="表示できる住まいがありません"
      text="蓄電システムのある住まいを追加すると、ここに発電や蓄電池の様子が表示されます。家族などに招待してもらう場合は、参加すると自動で表示されます。"
      action={{ label: '住まいを追加', run: '/account/new-home' }}
    />
  );
}
