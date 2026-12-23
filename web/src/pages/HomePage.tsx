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
      text="家が登録されるか、家族などから共有されると、ここに表示されます。"
    />
  );
}
