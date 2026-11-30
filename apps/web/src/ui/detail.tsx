import { useEffect, useState } from 'react';
import { useArtwork } from '../lib/artwork';
import { bytes, episodeCode, resolution, runtime } from '../lib/format';
import { library } from '../lib/library';
import type { Media, Title } from '../lib/merge';
import { Art, seasonCount } from './common';
import { Icon } from './icons';
import { openModal, play } from './ui';

function upNext(m: Media): Title {
  const started = m.titles.filter((t) => t.progress && !t.progress.played && t.progress.position > 0);
  if (started.length) return started.sort((a, b) => (b.progress?.updated_at ?? 0) - (a.progress?.updated_at ?? 0))[0]!;
  const lastPlayed = m.titles.reduce((at, t, i) => (t.progress?.played ? i : at), -1);
  return m.titles[lastPlayed + 1] ?? m.titles[0]!;
}

function Sources({ m }: { m: Media }) {
  const { servers, status } = library.use();
  const rows = m.titles.flatMap((t) => t.sources.map((s) => ({ t, s })));
  const byServer = servers
    .map((server) => ({ server, files: rows.filter((r) => r.s.server === server.key) }))
    .filter((g) => g.files.length);
  return (
    <section className="section">
      <h3>Sources</h3>
      <div className="table">
        {byServer.map(({ server, files }) => {
          const st = status[server.key]?.state ?? 'loading';
          const one = files.length === 1 ? files[0]!.s.item : null;
          const total = files.reduce((n, f) => n + f.s.item.size, 0);
          return (
            <div className="trow" key={server.key}>
              <span className={`dot ${st}`} />
              <span className="grow">
                <div style={{ fontWeight: 600 }}>{server.name}</div>
                <div className="sub">
                  {st === 'offline' ? 'Offline · showing its last catalog' : st === 'loading' ? 'Connecting…' : `Signed in as ${server.user}`}
                </div>
              </span>
              {one ? (
                <span className="num">
                  {[resolution(one), one.hdr?.toUpperCase(), one.video_codec?.toUpperCase(), one.container.toUpperCase(), bytes(one.size)].filter(Boolean).join('  ·  ')}
                </span>
              ) : (
                <span className="num">
                  {files.length} files · {bytes(total)}
                </span>
              )}
            </div>
          );
        })}
      </div>
    </section>
  );
}

function Episodes({ m }: { m: Media }) {
  const seasons = [...new Set(m.titles.map((t) => t.item.season ?? 0))].sort((a, b) => a - b);
  const [season, setSeason] = useState(() => upNext(m).item.season ?? seasons[0] ?? 0);
  const list = m.titles.filter((t) => (t.item.season ?? 0) === season);
  return (
    <section className="section">
      <h3>Episodes</h3>
      {seasons.length > 1 && (
        <div className="tabs">
          {seasons.map((s) => (
            <button key={s} className={s === season ? 'on' : ''} onClick={() => setSeason(s)}>
              {s === 0 ? 'Specials' : `Season ${s}`}
            </button>
          ))}
        </div>
      )}
      <div className={seasons.length > 1 ? '' : 'table'}>
        {list.map((t) => {
          const item = t.item;
          const pct = t.progress?.played ? 100 : item.duration_ms && t.progress ? (t.progress.position / item.duration_ms) * 100 : 0;
          const available = t.sources.some((s) => s.available);
          return (
            <div key={t.key} className={`ep ${available ? '' : 'muted-item'}`} onClick={() => available && play(t.key)}>
              <span className="n">{item.episode ?? '–'}</span>
              <div className="still">
                <Art server={t.origin.server} name={item.still ?? item.backdrop} fallback={episodeCode(item)} />
                {pct > 0 && (
                  <div className="bar">
                    <i style={{ width: `${pct}%` }} />
                  </div>
                )}
              </div>
              <div style={{ minWidth: 0 }}>
                <h4>{item.episode_title ?? episodeCode(item)}</h4>
                <p>{item.episode_overview ?? item.overview ?? ''}</p>
              </div>
              <div style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
                <span className="hint num" style={{ marginRight: 8 }}>{runtime(item.duration_ms)}</span>
                {t.sources.length > 1 && <span className="pill">{t.sources.length} copies</span>}
                <button
                  className="icon-btn small"
                  title="Fix match and categorize"
                  onClick={(e) => {
                    e.stopPropagation();
                    openModal({ kind: 'fix', media: m.id, title: t.key });
                  }}
                >
                  <Icon name="wand" size={16} />
                </button>
              </div>
            </div>
          );
        })}
      </div>
    </section>
  );
}

export function Detail({ id }: { id: string }) {
  const { media, ready } = library.use();
  const m = media.find((x) => x.id === id);
  const lead = m?.lead;
  const logo = useArtwork(lead?.origin.server, lead?.item.logo);
  const backdrop = useArtwork(lead?.origin.server, lead?.item.backdrop);
  useEffect(() => {
    if (m) document.title = `${m.title} · Flicks`;
    return () => {
      document.title = 'Flicks';
    };
  }, [m]);
  if (!m || !lead) return <div className="empty">{ready ? 'That title is no longer in the library.' : 'Loading…'}</div>;
  const item = lead.item;
  const next = upNext(m);
  const resume = next.progress && !next.progress.played && next.progress.position > 0;
  const available = m.titles.some((t) => t.sources.some((s) => s.available));
  const best = m.kind === 'tv' ? null : item;
  const meta = [
    m.year,
    m.kind === 'tv' ? `${seasonCount(m)} season${seasonCount(m) === 1 ? '' : 's'}` : runtime(item.duration_ms),
    m.kind === 'tv' ? `${m.titles.length} episodes` : null,
    best ? resolution(best) : null,
    best?.hdr?.toUpperCase(),
    item.edition,
  ].filter(Boolean);
  return (
    <div style={{ paddingBottom: 64 }}>
      <div className="band">
        {backdrop && <img src={backdrop} alt="" />}
        <button className="btn back" onClick={() => history.back()}>
          <Icon name="back" size={16} /> Back
        </button>
      </div>
      <div className="detail">
        <div className="poster-col">
          <div className="art">
            <Art server={lead.origin.server} name={item.poster} fallback={<>{m.title}<small>{m.year ?? ''}</small></>} />
          </div>
        </div>
        <div className="info">
          {logo ? <img className="logo" src={logo} alt={m.title} /> : <h1>{m.title}</h1>}
          <div className="meta num">
            {meta.map((x, i) => (
              <span key={i} style={{ display: 'contents' }}>
                {i > 0 && <span className="sep" />}
                <span>{x}</span>
              </span>
            ))}
            {!m.matched && <span className="pill accent">Needs match</span>}
          </div>
          <div className="actions">
            <button className="btn primary big" disabled={!available} onClick={() => play(next.key)}>
              <Icon name="play" size={16} />
              {resume ? 'Resume' : 'Play'}
              {m.kind === 'tv' && <span style={{ fontWeight: 500, opacity: 0.8 }}>{episodeCode(next.item)}</span>}
            </button>
            <button className="btn big" onClick={() => openModal({ kind: 'fix', media: m.id })}>
              <Icon name="wand" size={16} /> Fix Match & Categorize
            </button>
          </div>
          {item.overview && <p className="overview">{item.overview}</p>}
          <div className="tagline">
            <span className="pill">{m.category}</span>
            {m.tags.filter((t) => t !== m.category).map((t) => (
              <span key={t} className="pill">
                {t}
              </span>
            ))}
          </div>
        </div>
      </div>
      {m.kind === 'tv' && <Episodes m={m} />}
      <Sources m={m} />
    </div>
  );
}
