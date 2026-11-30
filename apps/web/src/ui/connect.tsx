import { useEffect, useState } from 'react';
import { addServer, library } from '../lib/library';
import { type Info, probe } from '../lib/net';
import { pairServer } from '../lib/pair';
import { Icon } from './icons';
import { go } from './router';
import { openModal, toast } from './ui';

function defaultName(): string {
  const ua = navigator.userAgent;
  const browser = /edg\//i.test(ua) ? 'Edge' : /firefox/i.test(ua) ? 'Firefox' : /chrome|crios/i.test(ua) ? 'Chrome' : /safari/i.test(ua) ? 'Safari' : 'Browser';
  const os = /iphone|ipad/i.test(ua) ? 'iOS' : /mac/i.test(ua) ? 'Mac' : /windows/i.test(ua) ? 'Windows' : /android/i.test(ua) ? 'Android' : /linux/i.test(ua) ? 'Linux' : '';
  return `Flicks Web · ${browser}${os ? ` on ${os}` : ''}`;
}

/** The Flicks server that served this page, if one did. */
let here: Promise<Info | null> | undefined;
export const servedBy = () => (here ??= probe(location.origin, undefined, 3000).catch(() => null));

export function ConnectForm({ onDone }: { onDone?: () => void }) {
  const [link, setLink] = useState('');
  const [base, setBase] = useState('');
  const [name, setName] = useState(defaultName);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [origin, setOrigin] = useState<Info | null>(null);
  const { servers } = library.use();
  useEffect(() => {
    void servedBy().then((info) => info && !servers.some((s) => s.key === info.key) && setOrigin(info));
  }, [servers]);

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const server = await pairServer(link, base, name.trim());
      await addServer(server);
      toast(`Connected to ${server.name}${server.admin ? ' as an admin' : ''}.`);
      onDone?.();
      go('server', server.key);
    } catch (err) {
      setError((err as Error).message);
    } finally {
      setBusy(false);
    }
  };

  return (
    <form onSubmit={submit} style={{ display: 'flex', flexDirection: 'column', gap: 16 }}>
      {origin && (
        <p className="hint" style={{ margin: 0 }}>
          This page is served by <b style={{ color: 'var(--text)' }}>{origin.name}</b>. Paste a link from it (run <code>flicks pair</code> or use Add Device in
          another app) and it connects at this address.
        </p>
      )}
      <label className="field">
        <span>Pairing link</span>
        <textarea className="input" rows={3} value={link} onChange={(e) => setLink(e.target.value)} placeholder="flicks://pair?key=…&code=…&addr=…" spellCheck={false} autoFocus />
      </label>
      <label className="field">
        <span>Server address (optional)</span>
        <input className="input" value={base} onChange={(e) => setBase(e.target.value)} placeholder="https://media.example.ts.net:8443" spellCheck={false} />
        <span className="hint" style={{ fontSize: 12 }}>
          For a server behind a tailnet name, tunnel or reverse proxy. Left empty, this page's own server and the link's addresses are tried.
        </span>
      </label>
      <label className="field">
        <span>This browser's name</span>
        <input className="input" value={name} onChange={(e) => setName(e.target.value)} maxLength={64} />
      </label>
      {error && <p className="error-text" style={{ margin: 0 }}>{error}</p>}
      <div style={{ display: 'flex', gap: 10 }}>
        <button className="btn primary" disabled={busy || !link.trim()}>
          {busy ? <Icon name="refresh" size={16} className="spin" /> : <Icon name="link" size={16} />}
          {busy ? 'Connecting…' : 'Connect'}
        </button>
      </div>
    </form>
  );
}

export function ConnectModal() {
  const close = () => openModal(null);
  return (
    <div className="scrim" onMouseDown={(e) => e.target === e.currentTarget && close()}>
      <div className="modal narrow" role="dialog" aria-label="Connect a server">
        <div className="modal-head">
          <div style={{ flex: 1 }}>
            <h2>Connect a server</h2>
            <div className="sub">Its library joins the others here. This browser gets its own key; nothing is shared between servers.</div>
          </div>
          <button className="icon-btn" onClick={close} aria-label="Close">
            <Icon name="x" />
          </button>
        </div>
        <div className="modal-body">
          <ConnectForm onDone={close} />
        </div>
      </div>
    </div>
  );
}
