// One server's settings: library folders, users, paired devices, and new pairing links.

import { useCallback, useEffect, useState } from 'react';
import { renderSVG } from 'uqr';
import { ago } from '../lib/format';
import { forgetServer, library, refresh } from '../lib/library';
import { call } from '../lib/net';
import type { Device, Folder, Pairing, User } from '../lib/types';
import { Icon } from './icons';
import { go, href } from './router';
import { toast } from './ui';

type Tab = 'folders' | 'users' | 'devices' | 'pair';

function useLoad<T>(load: () => Promise<T>, deps: unknown[]): [T | null, string | null, () => void] {
  const [data, setData] = useState<T | null>(null);
  const [error, setError] = useState<string | null>(null);
  const run = useCallback(() => {
    setError(null);
    load().then(setData, (e: Error) => setError(e.message));
  }, deps); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(run, [run]);
  return [data, error, run];
}

export function ServerAdmin({ serverKey }: { serverKey: string }) {
  const { servers, status, catalogs } = library.use();
  const server = servers.find((s) => s.key === serverKey);
  const [tab, setTab] = useState<Tab>('folders');
  if (!server) return <div className="empty">That server isn't connected to this browser.</div>;
  const st = status[server.key];
  const forget = async () => {
    if (!confirm(`Forget ${server.name}? Its titles leave this browser's library. The server keeps this browser listed until you remove it there.`)) return;
    await forgetServer(server.key);
    go('');
  };
  return (
    <div className="page">
      <div className="server-head">
        <div className="glyph">
          <Icon name="server" size={24} />
        </div>
        <div style={{ flex: 1, minWidth: 0 }}>
          <h1>{server.name}</h1>
          <div className="kv num">
            <span>
              <span className={`dot ${st?.state ?? 'loading'}`} style={{ display: 'inline-block', margin: '0 6px 1px 0' }} />
              <b>{st?.state === 'online' ? 'Online' : st?.state === 'offline' ? 'Offline' : 'Connecting'}</b>
              {st?.latency != null && st.state === 'online' ? ` · ${Math.round(st.latency)} ms` : ''}
            </span>
            <span>
              Address <b>{server.base.replace(/^https?:\/\//, '')}</b>
            </span>
            <span>
              Signed in as <b>{server.user}</b>
              {server.admin ? ' (admin)' : ''}
            </span>
            <span>
              <b>{catalogs.get(server.key)?.length ?? 0}</b> files
            </span>
            {st?.version && <span>v{st.version}</span>}
          </div>
          {st?.state === 'offline' && st.error && <p className="error-text" style={{ margin: '8px 0 0' }}>{st.error}</p>}
        </div>
        <a className="btn" href={href('server', server.key)}>
          Browse library
        </a>
        <button className="btn ghost danger" onClick={() => void forget()}>
          Forget
        </button>
      </div>
      {server.admin ? (
        <>
          <div className="tabs">
            {(['folders', 'users', 'devices', 'pair'] as Tab[]).map((t) => (
              <button key={t} className={tab === t ? 'on' : ''} onClick={() => setTab(t)}>
                {{ folders: 'Library folders', users: 'Users', devices: 'Devices', pair: 'Add device' }[t]}
              </button>
            ))}
          </div>
          {tab === 'folders' && <Folders serverKey={server.key} />}
          {tab === 'users' && <Users serverKey={server.key} />}
          {tab === 'devices' && <Devices serverKey={server.key} />}
          {tab === 'pair' && <Pair serverKey={server.key} />}
        </>
      ) : (
        <p className="hint">This browser is paired as {server.user}, who isn't an admin of this server.</p>
      )}
    </div>
  );
}

const serverOf = (key: string) => library.get().servers.find((s) => s.key === key)!;

function Folders({ serverKey }: { serverKey: string }) {
  const [folders, error, reload] = useLoad(() => call<Folder[]>(serverOf(serverKey), 'GET', '/admin/folders'), [serverKey]);
  const [path, setPath] = useState('');
  const [busy, setBusy] = useState(false);
  const add = async (e: React.FormEvent) => {
    e.preventDefault();
    setBusy(true);
    try {
      await call(serverOf(serverKey), 'POST', '/admin/folders', { json: { path: path.trim() } });
      setPath('');
      reload();
      toast('Folder added; scanning it now.');
      setTimeout(() => void refresh(serverKey), 3000);
    } catch (err) {
      toast((err as Error).message, true);
    } finally {
      setBusy(false);
    }
  };
  const removeFolder = async (f: Folder) => {
    if (!confirm(`Stop serving ${f.path}? The files stay on disk.`)) return;
    try {
      await call(serverOf(serverKey), 'DELETE', `/admin/folders/${f.id}`);
      reload();
      void refresh(serverKey);
    } catch (err) {
      toast((err as Error).message, true);
    }
  };
  return (
    <div>
      <form className="add-row" onSubmit={add}>
        <input className="input" style={{ flex: 1 }} value={path} onChange={(e) => setPath(e.target.value)} placeholder="/Volumes/Media/Movies or D:\Media" spellCheck={false} />
        <button className="btn" disabled={busy || !path.trim()}>
          <Icon name="plus" size={16} /> Add folder
        </button>
      </form>
      {error && <p className="error-text">{error}</p>}
      <div className="table">
        {folders?.map((f) => (
          <div className="trow" key={f.id}>
            <Icon name="folder" />
            <span className="grow">
              <div style={{ fontWeight: 600 }}>{f.name || f.path}</div>
              <div className="sub">{f.path}</div>
            </span>
            <button className="btn ghost small danger" onClick={() => void removeFolder(f)}>
              Remove
            </button>
          </div>
        ))}
        {folders?.length === 0 && <p className="hint" style={{ padding: '14px 4px' }}>No folders yet. Add one this server can read.</p>}
      </div>
    </div>
  );
}

function Users({ serverKey }: { serverKey: string }) {
  const [users, error, reload] = useLoad(() => call<User[]>(serverOf(serverKey), 'GET', '/admin/users'), [serverKey]);
  const [name, setName] = useState('');
  const [admin, setAdmin] = useState(false);
  const add = async (e: React.FormEvent) => {
    e.preventDefault();
    try {
      await call(serverOf(serverKey), 'POST', '/admin/users', { json: { name: name.trim(), admin } });
      setName('');
      setAdmin(false);
      reload();
    } catch (err) {
      toast((err as Error).message, true);
    }
  };
  return (
    <div>
      <form className="add-row" onSubmit={add}>
        <input className="input" style={{ flex: 1 }} value={name} onChange={(e) => setName(e.target.value)} placeholder="Name" maxLength={64} />
        <label className="hint" style={{ display: 'flex', gap: 8, alignItems: 'center' }}>
          <input type="checkbox" className="check" checked={admin} onChange={(e) => setAdmin(e.target.checked)} /> Admin
        </label>
        <button className="btn" disabled={!name.trim()}>
          <Icon name="plus" size={16} /> Add user
        </button>
      </form>
      {error && <p className="error-text">{error}</p>}
      <div className="table">
        {users?.map((u) => (
          <div className="trow" key={u.id}>
            <Icon name="user" />
            <span className="grow" style={{ fontWeight: 600 }}>
              {u.name}
            </span>
            {u.admin && <span className="pill">Admin</span>}
          </div>
        ))}
      </div>
    </div>
  );
}

function Devices({ serverKey }: { serverKey: string }) {
  const [devices, error, reload] = useLoad(() => call<Device[]>(serverOf(serverKey), 'GET', '/admin/devices'), [serverKey]);
  const removeDevice = async (d: Device) => {
    if (!confirm(`Remove ${d.name}? It can't reach this server again until it's paired anew.`)) return;
    try {
      await call(serverOf(serverKey), 'DELETE', `/admin/devices/${d.id}`);
      reload();
    } catch (err) {
      toast((err as Error).message, true);
    }
  };
  return (
    <div>
      {error && <p className="error-text">{error}</p>}
      <div className="table" style={{ marginTop: 12 }}>
        {devices?.map((d) => (
          <div className="trow" key={d.id}>
            <Icon name="device" />
            <span className="grow">
              <div style={{ fontWeight: 600 }}>{d.name}</div>
              <div className="sub">
                {d.user} · paired {ago(d.created_at)}
              </div>
            </span>
            <button className="btn ghost small danger" onClick={() => void removeDevice(d)}>
              Remove
            </button>
          </div>
        ))}
      </div>
    </div>
  );
}

function Pair({ serverKey }: { serverKey: string }) {
  const server = serverOf(serverKey);
  const [user, setUser] = useState('');
  const [admin, setAdmin] = useState(false);
  const [pairing, setPairing] = useState<(Pairing & { until: number }) | null>(null);
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    if (!pairing) return;
    const t = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  }, [pairing]);
  const open = async (e: React.FormEvent) => {
    e.preventDefault();
    try {
      // The address this browser uses goes first, so other browsers try it first too.
      const u = new URL(server.base);
      const addrs = [u.port ? u.host : `${u.host}:${u.protocol === 'https:' ? 443 : 80}`];
      const p = await call<Pairing>(server, 'POST', '/admin/pair', { json: { user: user.trim(), admin, addrs } });
      setPairing({ ...p, until: Date.now() + p.expires_in * 1000 });
    } catch (err) {
      toast((err as Error).message, true);
    }
  };
  const left = pairing ? Math.max(0, Math.round((pairing.until - now) / 1000)) : 0;
  return (
    <div>
      <form className="add-row" onSubmit={open}>
        <input className="input" style={{ flex: 1 }} value={user} onChange={(e) => setUser(e.target.value)} placeholder="Who is it for? (a user name; new names are created)" maxLength={64} />
        <label className="hint" style={{ display: 'flex', gap: 8, alignItems: 'center' }}>
          <input type="checkbox" className="check" checked={admin} onChange={(e) => setAdmin(e.target.checked)} /> Admin
        </label>
        <button className="btn primary" disabled={!user.trim()}>
          <Icon name="link" size={16} /> Make pairing link
        </button>
      </form>
      {pairing && (
        <div style={{ display: 'flex', gap: 28, padding: '18px 4px', borderTop: '1px solid var(--line)' }}>
          <div className="qr" dangerouslySetInnerHTML={{ __html: renderSVG(pairing.link, { border: 1 }) }} />
          <div style={{ flex: 1, minWidth: 0, display: 'flex', flexDirection: 'column', gap: 12 }}>
            <div>
              <div style={{ fontWeight: 600, fontSize: 15 }}>Scan with the Flicks app, or paste the link</div>
              <div className="hint num">{left > 0 ? `Works once, for the next ${Math.floor(left / 60)}:${String(left % 60).padStart(2, '0')}` : 'Expired. Make another.'}</div>
            </div>
            <div className="link-box">{pairing.link}</div>
            <div>
              <button
                className="btn small"
                onClick={() => navigator.clipboard.writeText(pairing.link).then(() => toast('Link copied.'), () => toast("Couldn't copy.", true))}
              >
                Copy link
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
