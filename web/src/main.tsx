// Before everything that has a style sheet of its own, since those say more about the same things.
import './ui/ui.module.css';
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { BrowserRouter } from 'react-router';
import { App } from './App';
import { followAppearance } from './appearance';
import { watchInstall } from './pwa/install';
import { registerWorker } from './pwa/register';
import { reloadForMissingParts } from './reload';
import { tidyAddress } from './session/returnTo';
import { SessionStore } from './session/store';
import './styles/tokens.css';
import './styles/base.css';

followAppearance();
reloadForMissingParts();
watchInstall();
registerWorker();
tidyAddress();

const root = document.getElementById('root');
if (!root) throw new Error('index.html has no #root');

createRoot(root).render(
  <StrictMode>
    <BrowserRouter>
      <App store={new SessionStore()} />
    </BrowserRouter>
  </StrictMode>,
);
