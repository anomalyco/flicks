import { type ReactNode, useEffect, useRef, useState } from 'react';
import { useArtwork } from '../lib/artwork';
import { episodeCode, runtime } from '../lib/format';
import { library } from '../lib/library';
import type { Media, Title } from '../lib/merge';
import { href } from './router';
import { play } from './ui';

/** True once the element has come near the viewport, so offscreen artwork isn't fetched. */
function useSeen<T extends Element>(): [React.RefObject<T | null>, boolean] {
  const ref = useRef<T>(null);
  const [seen, setSeen] = useState(false);
  useEffect(() => {
    const el = ref.current;
    if (!el || seen) return;
    const io = new IntersectionObserver((entries) => entries.some((e) => e.isIntersecting) && setSeen(true), { rootMargin: '400px' });
    io.observe(el);
    return () => io.disconnect();
  }, [seen]);
  return [ref, seen];
}

/** A server's artwork, or a flat placeholder with the title while it loads or when there's none. */
export function Art({ server, name, fallback }: { server: string | undefined; name: string | null | undefined; fallback?: ReactNode }) {
  const [ref, seen] = useSeen<HTMLDivElement>();
  const url = useArtwork(server, name, seen);
  return (
    <div ref={ref} style={{ position: 'absolute', inset: 0 }}>
      {url ? <img src={url} alt="" decoding="async" style={{ width: '100%', height: '100%', objectFit: 'cover' }} /> : <div className="ph">{fallback}</div>}
    </div>
  );
}

export function ServerPills({ servers }: { servers: string[] }) {
  const { servers: all, status } = library.use();
  if (servers.length < 2) return null;
  return (
    <div className="srcs">
      {servers.map((key) => (
        <span key={key} className={`pill ${status[key]?.state === 'online' ? '' : 'off'}`}>
          {all.find((s) => s.key === key)?.name ?? 'Server'}
        </span>
      ))}
    </div>
  );
}

export function seasonCount(m: Media): number {
  return new Set(m.titles.map((t) => t.item.season ?? 0)).size;
}

export function MediaPoster({ m }: { m: Media }) {
  const sub =
    m.kind === 'tv'
      ? `${seasonCount(m)} season${seasonCount(m) === 1 ? '' : 's'} · ${m.titles.length} ep`
      : [m.year, runtime(m.lead.item.duration_ms)].filter(Boolean).join(' · ');
  return (
    <a href={href('m', m.id)} className={`poster ${m.available ? '' : 'muted-item'}`} title={m.available ? m.title : `${m.title} (offline)`}>
      <div className="art">
        <Art server={m.lead.origin.server} name={m.lead.item.poster} fallback={<>{m.title}<small>{m.year ?? ''}</small></>} />
      </div>
      <div className="t">{m.title}</div>
      <div className="m num">
        {sub}
        {!m.matched && <span className="pill accent" style={{ height: 18 }}>Needs match</span>}
      </div>
      <ServerPills servers={m.servers} />
    </a>
  );
}

/** A 16:9 still or backdrop with a progress bar under it: Continue Watching. */
export function WideTitle({ t }: { t: Title }) {
  const item = t.item;
  const position = t.progress?.position ?? 0;
  const pct = item.duration_ms ? Math.min(100, (position / item.duration_ms) * 100) : 0;
  const left = item.duration_ms ? runtime(item.duration_ms - position) : '';
  const available = t.sources.some((s) => s.available);
  return (
    <button className={`wide-item ${available ? '' : 'muted-item'}`} onClick={() => available && play(t.key)}>
      <div className="art">
        <Art server={t.origin.server} name={item.still ?? item.backdrop} fallback={item.title} />
      </div>
      <div className="bar">
        <i style={{ width: `${pct}%` }} />
      </div>
      <div className="t">{item.title}</div>
      <div className="m num">
        {item.episode != null ? `${episodeCode(item)}${item.episode_title ? ` · ${item.episode_title}` : ''}` : left ? `${left} left` : ''}
      </div>
    </button>
  );
}

export function Grid({ items }: { items: Media[] }) {
  return (
    <div className="grid">
      {items.map((m) => (
        <MediaPoster key={m.id} m={m} />
      ))}
    </div>
  );
}
