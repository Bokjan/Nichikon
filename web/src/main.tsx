import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { BrowserRouter } from 'react-router';
import { App } from './App';
import { reloadForMissingParts } from './reload';
import { tidyAddress } from './session/returnTo';
import { SessionStore } from './session/store';
import './styles/tokens.css';
import './styles/base.css';

reloadForMissingParts();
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
