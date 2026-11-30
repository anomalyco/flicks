import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { start } from './lib/library';
import { App } from './ui/app';
import './styles.css';

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
void start();
