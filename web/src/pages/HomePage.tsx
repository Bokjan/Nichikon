import { Navigate } from 'react-router';
import { useSites } from '../layout/Layout';
import { firstSite } from '../layout/sites';
import { Message } from './Message';

/** `/` leads to the home that was used last. */
export function HomePage() {
  const site = firstSite(useSites());
  if (site) return <Navigate to={`/sites/${site.id}`} replace />;
  return (
    <Message
      title="表示できる家がありません"
      text="蓄電システムのある家を追加すると、ここに発電や蓄電池の様子が表示されます。家族などから共有してもらうのを待っているときは、共有されると自動で表示されます。"
      action={{ label: '家を追加', run: '/account/new-home' }}
    />
  );
}
