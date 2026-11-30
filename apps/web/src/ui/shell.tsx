import lockup from '../../../../assets/brand/lockup.svg';
import { library, refreshAll } from '../lib/library';
import { DEFAULT_CATEGORY, type Media } from '../lib/merge';
import { activeCount, uploads } from '../lib/uploads';
import { Icon, type IconName } from './icons';
import { href } from './router';
import { openModal, ui } from './ui';

export function categories(media: Media[]): { name: string; count: number }[] {
  const counts = new Map<string, number>();
  for (const m of media) {
    counts.set(m.category, (counts.get(m.category) ?? 0) + 1);
    for (const tag of m.tags) if (tag !== m.category) counts.set(tag, (counts.get(tag) ?? 0) + 1);
  }
  const defaults = Object.values(DEFAULT_CATEGORY);
  return [...counts]
    .map(([name, count]) => ({ name, count }))
    .sort((a, b) => Number(defaults.includes(b.name)) - Number(defaults.includes(a.name)) || a.name.localeCompare(b.name));
}

function Nav({ to, icon, label, on, badge, quiet }: { to: string; icon?: IconName; label: string; on: boolean; badge?: number; quiet?: boolean }) {
  return (
    <a className={`nav ${on ? 'on' : ''} ${icon ? '' : 'sub'}`} href={to}>
      {icon && <Icon name={icon} />}
      <span className="label">{label}</span>
      {!!badge && <span className={`badge ${quiet ? 'quiet' : ''}`}>{badge}</span>}
    </a>
  );
}

export function Sidebar({ route }: { route: string[] }) {
  const { servers, status, media, catalogs } = library.use();
  const { jobs } = uploads.use();
  const [page, arg] = route;
  const active = activeCount(jobs);
  const unmatched = media.filter((m) => !m.matched).length;
  const cats = categories(media);
  return (
    <aside className="side">
      <a className="side-brand" href="#/" aria-label="Flicks home">
        <img src={lockup} alt="Flicks" />
      </a>
      <nav className="side-scroll">
        <Nav to="#/" icon="home" label="Home" on={!page} />
        <Nav to={href('movies')} icon="film" label="Movies" on={page === 'movies'} />
        <Nav to={href('tv')} icon="tv" label="TV Shows" on={page === 'tv'} />
        <Nav to={href('categories')} icon="tag" label="Categories" on={page === 'categories' || page === 'category'} />
        {(page === 'categories' || page === 'category') &&
          cats.map((c) => <Nav key={c.name} to={href('category', c.name)} label={c.name} on={page === 'category' && arg === c.name} badge={c.count} quiet />)}
        <Nav to={href('organize')} icon="wand" label="Organize" on={page === 'organize'} badge={unmatched} quiet />
        <button className="nav" onClick={() => uploads.set((s) => ({ ...s, open: true }))}>
          <Icon name="upload" />
          <span className="label">Uploads</span>
          {!!active && <span className="badge">{active}</span>}
        </button>

        <div className="side-label">
          Servers
          <button onClick={() => openModal({ kind: 'connect' })} title="Connect a server" aria-label="Connect a server">
            <Icon name="plus" size={16} />
          </button>
        </div>
        {servers.map((s) => {
          const st = status[s.key]?.state ?? 'loading';
          const count = catalogs.get(s.key)?.length ?? 0;
          return (
            <div className="server-row" key={s.key}>
              <a className={`nav ${page === 'server' && arg === s.key ? 'on' : ''}`} href={href('server', s.key)} title={st === 'offline' ? `${s.name}: ${status[s.key]?.error ?? 'offline'}` : s.name}>
                <span className={`dot ${st}`} />
                <span className="label" style={{ color: st === 'offline' ? 'var(--dim)' : undefined }}>{s.name}</span>
                <span className="badge quiet num">{count}</span>
              </a>
              {s.admin && (
                <a className="gear" href={href('admin', s.key)} title="Server settings" aria-label={`${s.name} settings`}>
                  <Icon name="gear" size={16} />
                </a>
              )}
            </div>
          );
        })}
      </nav>
      <div className="side-foot">
        <button className="btn" style={{ width: '100%', justifyContent: 'center' }} onClick={() => openModal({ kind: 'connect' })}>
          <Icon name="plus" size={16} /> Connect Server
        </button>
      </div>
    </aside>
  );
}

export function TopBar() {
  const { search } = ui.use();
  const { status } = library.use();
  const loading = Object.values(status).some((s) => s.state === 'loading');
  return (
    <header className="top">
      <label className="search">
        <Icon name="search" size={16} />
        <input
          value={search}
          placeholder="Search every server"
          onChange={(e) => {
            const value = e.target.value;
            ui.set((s) => ({ ...s, search: value }));
            if (value && !location.hash.startsWith('#/search')) location.hash = '#/search';
            if (!value && location.hash.startsWith('#/search')) history.back();
          }}
        />
      </label>
      <div className="spacer" />
      <button className="icon-btn" onClick={() => void refreshAll()} title="Refresh every server" aria-label="Refresh">
        <Icon name="refresh" className={loading ? 'spin' : ''} />
      </button>
      <button className="btn" onClick={() => uploads.set((s) => ({ ...s, open: true }))}>
        <Icon name="upload" size={16} /> Upload
      </button>
    </header>
  );
}
