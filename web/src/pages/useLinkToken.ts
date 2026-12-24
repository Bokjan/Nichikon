import { useEffect, useState } from 'react';
import { useLocation, useNavigate } from 'react-router';

/**
 * The secret in the link that has led to this page: what follows the `#`. It is as good as a password. So it is
 * taken out of the address at once, whatever else has to be waited for, and kept nowhere but here.
 */
export function useLinkToken(): string {
  const { hash, pathname } = useLocation();
  const navigate = useNavigate();
  const [token, setToken] = useState(hash.slice(1));
  // Not a layout effect: when the page is loaded, the router does not listen yet at that moment.
  useEffect(() => {
    // Also if another link is opened in the same tab, which does not load the page again.
    if (hash === '') return;
    setToken(hash.slice(1));
    navigate(pathname, { replace: true });
  }, [hash, pathname, navigate]);
  return token;
}
