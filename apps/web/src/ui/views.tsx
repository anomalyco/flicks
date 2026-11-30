import { useMemo, useState } from 'react';
import lockup from '../../../../assets/brand/lockup.svg';
import { library } from '../lib/library';
import { DEFAULT_CATEGORY, type Media, normalize } from '../lib/merge';
import { Grid, MediaPoster, WideTitle } from './common';
import { Icon } from './icons';
import { href } from './router';
import { ConnectForm } from './connect';
import { categories } from './shell';
import { ui } from './ui';

type Sort = 'title' | 'added' | 'year';

function sorted(items: Media[], sort: Sort): Media[] {
  const list = [...items];
  if (sort === 'added') list.sort((a, b) => b.addedAt - a.addedAt);
  else if (sort === 'year') list.sort((a, b) => (b.year ?? 0) - (a.year ?? 0) || a.title.localeCompare(b.title));
  else list.sort((a, b) => a.title.localeCompare(b.title, undefined, { sensitivity: 'base' }));
  return list;
}

export function Welcome() {
  return (
    <div className="welcome">
      <img className="lockup" src={lockup} alt="Flicks" />
      <h1>Connect your first server</h1>
      <p>Paste a pairing link from any Flicks server. Add as many as you like; their libraries show up here as one.</p>
      <ConnectForm />
    </div>
  );
}

function Row({ title, to, children, wide }: { title: string; to?: string; children: React.ReactNode; wide?: boolean }) {
  return (
    <section className="row">
      <div className="row-head">
        <h2>{title}</h2>
        {to && <a href={to}>See all</a>}
      </div>
      <div className={`strip ${wide ? 'wide' : ''}`}>{children}</div>
    </section>
  );
}

export function Home() {
  const { titles, media, servers, ready } = library.use();
  const watching = useMemo(
    () =>
      titles
        .filter((t) => t.progress && t.progress.position > 0 && !t.progress.played)
        .sort((a, b) => (b.progress?.updated_at ?? 0) - (a.progress?.updated_at ?? 0))
        .slice(0, 20),
    [titles],
  );
  // Titles filed under another category (Documentaries, Home Videos) get that category's row instead.
  const recent = (kind: Media['kind']) =>
    sorted(media.filter((m) => m.kind === kind && m.category === DEFAULT_CATEGORY[kind]), 'added').slice(0, 24);
  const extra = categories(media).filter((c) => !['Movies', 'TV Shows', 'Other'].includes(c.name));
  if (ready && !servers.length) return <Welcome />;
  return (
    <div className="page">
      {watching.length > 0 && (
        <Row title="Continue Watching" wide>
          {watching.map((t) => (
            <WideTitle key={t.key} t={t} />
          ))}
        </Row>
      )}
      {recent('movie').length > 0 && (
        <Row title="Recently Added Movies" to={href('movies')}>
          {recent('movie').map((m) => (
            <MediaPoster key={m.id} m={m} />
          ))}
        </Row>
      )}
      {recent('tv').length > 0 && (
        <Row title="Recently Added TV" to={href('tv')}>
          {recent('tv').map((m) => (
            <MediaPoster key={m.id} m={m} />
          ))}
        </Row>
      )}
      {extra.map((c) => (
        <Row key={c.name} title={c.name} to={href('category', c.name)}>
          {sorted(media.filter((m) => m.category === c.name || m.tags.includes(c.name)), 'added').slice(0, 24).map((m) => (
            <MediaPoster key={m.id} m={m} />
          ))}
        </Row>
      ))}
      {ready && servers.length > 0 && media.length === 0 && (
        <div className="empty">
          <Icon name="film" size={28} />
          <h2>Nothing here yet</h2>
          Drop video files anywhere on this window to upload them, or add a library folder in a server's settings.
        </div>
      )}
    </div>
  );
}

export function Browse({ title, items, empty }: { title: string; items: Media[]; empty?: string }) {
  const [sort, setSort] = useState<Sort>('title');
  return (
    <div className="page">
      <div className="page-head">
        <h1>{title}</h1>
        <span className="count num">{items.length}</span>
        <span className="spacer" />
        <div className="seg" role="tablist">
          {(['title', 'added', 'year'] as Sort[]).map((s) => (
            <button key={s} className={sort === s ? 'on' : ''} onClick={() => setSort(s)}>
              {{ title: 'Title', added: 'Recently added', year: 'Year' }[s]}
            </button>
          ))}
        </div>
      </div>
      {items.length ? <Grid items={sorted(items, sort)} /> : <div className="empty">{empty ?? 'Nothing here yet.'}</div>}
    </div>
  );
}

export function Categories() {
  const { media } = library.use();
  const cats = categories(media);
  const unmatched = media.filter((m) => !m.matched).length;
  return (
    <div className="page categories">
      <div className="page-head">
        <h1>Categories</h1>
        <span className="count num">{cats.length}</span>
      </div>
      <div className="table">
        {cats.map((c) => (
          <a key={c.name} className="trow click" href={href('category', c.name)}>
            <Icon name="tag" />
            <span className="grow t">{c.name}</span>
            <span className="num">{c.count}</span>
            <Icon name="chevron" size={16} />
          </a>
        ))}
        <a className="trow click" href={href('organize')}>
          <Icon name="wand" />
          <span className="grow">
            <span className="t">Needs Match</span>
            <div className="sub">Titles TMDB couldn't place, to match or categorize by hand</div>
          </span>
          <span className="num">{unmatched}</span>
          <Icon name="chevron" size={16} />
        </a>
      </div>
    </div>
  );
}

export function Search() {
  const { media } = library.use();
  const { search } = ui.use();
  const q = normalize(search);
  const hits = q
    ? media.filter(
        (m) =>
          normalize(m.title).includes(q) ||
          m.titles.some((t) => t.item.episode_title && normalize(t.item.episode_title).includes(q)) ||
          normalize(m.category).includes(q),
      )
    : [];
  return <Browse title={search ? `“${search}”` : 'Search'} items={hits} empty="No titles match on any server." />;
}
