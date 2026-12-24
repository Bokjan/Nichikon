import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { StrictMode } from 'react';
import { MemoryRouter, useLocation, useNavigate } from 'react-router';
import { App } from '../App';
import { SessionStore } from '../session/store';

let navigate: ReturnType<typeof useNavigate>;

function Address() {
  const location = useLocation();
  navigate = useNavigate();
  return <div data-testid="address">{JSON.stringify(location)}</div>;
}

/** Opens the whole program at an address, as a browser does. */
export function openApp(path: string) {
  const store = new SessionStore();
  render(
    <StrictMode>
      <MemoryRouter initialEntries={[path]}>
        <App store={store} />
        <Address />
      </MemoryRouter>
    </StrictMode>,
  );
  /** The entry of the history, with everything that is kept in it. */
  const entry = () => screen.getByTestId('address').textContent ?? '';
  return {
    store,
    user: userEvent.setup(),
    entry,
    path: () => JSON.parse(entry()).pathname as string,
    /** What typing an address into the bar does if only the part after the `#` changes. */
    go: (path: string) => navigate(path),
    back: () => void navigate(-1),
  };
}

export const heading = (name: string) => screen.findByRole('heading', { level: 1, name });
