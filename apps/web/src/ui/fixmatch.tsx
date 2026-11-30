// Fix Match & Categorize: re-match a title on TMDB, or set its facts and category by hand, on every
// file of it (or of one episode) on servers this browser administers.

import { useEffect, useMemo, useState } from 'react';
import { episodeCode } from '../lib/format';
import { dropItem, library, replaceItem } from '../lib/library';
import { DEFAULT_CATEGORY, type Media, kindOf } from '../lib/merge';
import { q } from '../lib/bytes';
import { call } from '../lib/net';
import type { Item, ItemPatch, MediaType, Server, TmdbResult } from '../lib/types';
import { Icon } from './icons';
import { go } from './router';
import { categories } from './shell';
import { openModal, toast } from './ui';

export const BASE_CATEGORIES = ['Movies', 'TV Shows', 'Anime', 'Documentaries', 'Kids', 'Concerts', 'Other'];

interface Target {
  server: Server;
  item: Item;
}

/** Every editable file of a title: the sources on online servers this browser is an admin of. */
export function targets(m: Media, titleKey?: string): { editable: Target[]; locked: number } {
  const { servers, status } = library.get();
  const all = m.titles.filter((t) => !titleKey || t.key === titleKey).flatMap((t) => t.sources);
  const editable = all.flatMap((s) => {
    const server = servers.find((x) => x.key === s.server);
    return server?.admin && status[s.server]?.state === 'online' ? [{ server, item: s.item }] : [];
  });
  return { editable, locked: all.length - editable.length };
}

/** Patches every target; the edited items replace the old ones in the library. */
export async function patchAll(list: Target[], patch: ItemPatch | ((t: Target) => ItemPatch)): Promise<number> {
  const results = await Promise.allSettled(
    list.map(async (t) => {
      const body = typeof patch === 'function' ? patch(t) : patch;
      const { item } = await call<{ item: Item }>(t.server, 'PATCH', `/admin/items/${t.item.id}`, { json: body });
      replaceItem(t.server.key, item);
    }),
  );
  const failed = results.filter((r) => r.status === 'rejected') as PromiseRejectedResult[];
  if (failed.length) throw new Error(`${failed.length} of ${list.length} files weren't updated: ${(failed[0]!.reason as Error).message}`);
  return list.length;
}

export function CategorySelect({ value, onChange, className }: { value: string; onChange: (v: string) => void; className?: string }) {
  const { media } = library.use();
  const options = useMemo(() => [...new Set([...BASE_CATEGORIES, ...categories(media).map((c) => c.name), value].filter(Boolean))], [media, value]);
  const [custom, setCustom] = useState(false);
  if (custom)
    return (
      <input
        className={`input ${className ?? ''}`}
        autoFocus
        placeholder="New category"
        defaultValue=""
        onBlur={(e) => {
          if (e.target.value.trim()) onChange(e.target.value.trim());
          setCustom(false);
        }}
        onKeyDown={(e) => e.key === 'Enter' && (e.target as HTMLInputElement).blur()}
      />
    );
  return (
    <select className={`input ${className ?? ''}`} value={value} onChange={(e) => (e.target.value === '\u0000' ? setCustom(true) : onChange(e.target.value))}>
      {options.map((o) => (
        <option key={o} value={o}>
          {o}
        </option>
      ))}
      <option value={'\u0000'}>Custom…</option>
    </select>
  );
}

function Poster({ url }: { url: string | null }) {
  const [ok, setOk] = useState(true);
  return <div className="thumb">{url && ok && <img src={url} alt="" onError={() => setOk(false)} />}</div>;
}

export function FixMatch({ mediaId, titleKey }: { mediaId: string; titleKey?: string }) {
  const { media } = library.use();
  const m = media.find((x) => x.id === mediaId);
  const title = m?.titles.find((t) => t.key === titleKey);
  const lead = title ?? m?.lead;
  const item = lead?.item;
  const close = () => openModal(null);
  const [tab, setTab] = useState<'match' | 'edit'>('match');
  const [query, setQuery] = useState(item?.title ?? '');
  const [kind, setKind] = useState<'all' | 'movie' | 'tv'>(m?.kind === 'tv' ? 'tv' : m?.kind === 'movie' ? 'movie' : 'all');
  const [year, setYear] = useState(m?.kind === 'tv' ? '' : String(item?.year ?? ''));
  const [results, setResults] = useState<TmdbResult[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [form, setForm] = useState(() => ({
    title: item?.title ?? '',
    year: item?.year != null ? String(item.year) : '',
    media_type: (item ? kindOf(item) : 'movie') as MediaType,
    season: item?.season != null ? String(item.season) : '',
    episode: item?.episode != null ? String(item.episode) : '',
    category: m?.category ?? 'Movies',
    tags: (m?.tags ?? []).join(', '),
  }));
  const { editable, locked } = m ? targets(m, titleKey) : { editable: [], locked: 0 };
  const single = editable.length > 0 && new Set(editable.map((t) => `${t.item.season}|${t.item.episode}`)).size === 1;

  const search = async () => {
    const server = editable[0]?.server;
    if (!server || !query.trim()) return;
    setBusy(true);
    setError(null);
    try {
      const params = `q=${q(query.trim())}&media=${kind}${year.trim() ? `&year=${q(year.trim())}` : ''}`;
      const reply = await call<{ results: TmdbResult[] }>(server, 'GET', `/admin/tmdb/search?${params}`);
      setResults(reply.results);
    } catch (e) {
      setError((e as Error).message);
    } finally {
      setBusy(false);
    }
  };
  useEffect(() => {
    if (tab === 'match' && results === null && editable.length) void search();
  }, [tab]); // eslint-disable-line react-hooks/exhaustive-deps

  const done = (count: number, what: string) => {
    toast(`${what} on ${count} file${count === 1 ? '' : 's'}.`);
    close();
  };

  const match = async (r: TmdbResult) => {
    setBusy(true);
    setError(null);
    try {
      const n = await patchAll(editable, { tmdb_id: r.tmdb_id, tmdb_media: r.media, media_type: r.media });
      done(n, `Matched to ${r.title}${r.year ? ` (${r.year})` : ''}`);
      if (location.hash.startsWith('#/m/')) go('m', r.media === 'tv' ? `tv:${r.tmdb_id}` : `movie:t|movie|${r.tmdb_id}|null|null`);
    } catch (e) {
      setError((e as Error).message);
    } finally {
      setBusy(false);
    }
  };

  const num = (s: string) => (s.trim() === '' ? null : Number(s));
  const saveEdits = async () => {
    setBusy(true);
    setError(null);
    try {
      const tags = form.tags.split(',').map((t) => t.trim()).filter(Boolean);
      const patch: ItemPatch = {
        title: form.title.trim() || undefined,
        year: num(form.year),
        media_type: form.media_type,
        category: form.category || null,
        tags,
      };
      if (single && form.media_type === 'tv') Object.assign(patch, { season: num(form.season), episode: num(form.episode) });
      const n = await patchAll(editable, patch);
      done(n, 'Saved');
    } catch (e) {
      setError((e as Error).message);
    } finally {
      setBusy(false);
    }
  };

  const reset = async () => {
    setBusy(true);
    try {
      done(await patchAll(editable, { reset_override: true }), 'Back to the automatic match');
    } catch (e) {
      setError((e as Error).message);
    } finally {
      setBusy(false);
    }
  };

  const removeAll = async (deleteFile: boolean) => {
    const what = deleteFile ? 'Delete these files from disk on' : 'Remove from the library on';
    if (!confirm(`${what} ${editable.length} file${editable.length === 1 ? '' : 's'}?`)) return;
    setBusy(true);
    try {
      await Promise.all(
        editable.map(async (t) => {
          await call(t.server, 'DELETE', `/admin/items/${t.item.id}?delete_file=${deleteFile}`);
          dropItem(t.server.key, t.item.id);
        }),
      );
      close();
      go('');
    } catch (e) {
      setError((e as Error).message);
    } finally {
      setBusy(false);
    }
  };

  if (!m || !item) return null;
  const set = (patch: Partial<typeof form>) => setForm((f) => ({ ...f, ...patch }));
  const servers = [...new Set(editable.map((t) => t.server.name))];
  return (
    <div className="scrim" onMouseDown={(e) => e.target === e.currentTarget && close()}>
      <div className="modal" role="dialog" aria-label="Fix match and categorize">
        <div className="modal-head">
          <div style={{ flex: 1, minWidth: 0 }}>
            <h2>Fix Match & Categorize</h2>
            <div className="sub">
              {m.title}
              {title ? ` · ${episodeCode(title.item)}` : m.year ? ` (${m.year})` : ''} · {editable.length} file{editable.length === 1 ? '' : 's'}
              {servers.length ? ` on ${servers.join(', ')}` : ''}
            </div>
          </div>
          <button className="icon-btn" onClick={close} aria-label="Close">
            <Icon name="x" />
          </button>
        </div>
        <div style={{ padding: '0 22px' }}>
          <div className="tabs" style={{ marginBottom: 0, borderBottom: 0 }}>
            <button className={tab === 'match' ? 'on' : ''} onClick={() => setTab('match')}>
              Match on TMDB
            </button>
            <button className={tab === 'edit' ? 'on' : ''} onClick={() => setTab('edit')}>
              Edit details & category
            </button>
          </div>
        </div>
        <div className="modal-body" style={{ borderTop: '1px solid var(--line)' }}>
          {!editable.length && <p className="error-text">Only an admin of an online server with this title can change it.</p>}
          {tab === 'match' ? (
            <>
              <form
                className="toolbar"
                onSubmit={(e) => {
                  e.preventDefault();
                  void search();
                }}
              >
                <input className="input" style={{ flex: 1 }} value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Search TMDB" autoFocus />
                <input className="input num" style={{ width: 84 }} value={year} onChange={(e) => setYear(e.target.value)} placeholder="Year" inputMode="numeric" />
                <div className="seg">
                  {(['all', 'movie', 'tv'] as const).map((k) => (
                    <button type="button" key={k} className={kind === k ? 'on' : ''} onClick={() => setKind(k)}>
                      {{ all: 'All', movie: 'Movie', tv: 'TV' }[k]}
                    </button>
                  ))}
                </div>
                <button className="btn" disabled={busy || !editable.length}>
                  <Icon name="search" size={16} /> Search
                </button>
              </form>
              {results?.length === 0 && <p className="hint">No matches on TMDB. Try a shorter title, or no year.</p>}
              <div className="table" style={{ borderTop: results?.length ? '1px solid var(--line)' : 0 }}>
                {results?.map((r) => {
                  const current = r.tmdb_id === item.tmdb_id && r.media === item.tmdb_media;
                  return (
                    <button key={`${r.media}:${r.tmdb_id}`} className={`result ${current ? 'current' : ''}`} disabled={busy} onClick={() => void match(r)}>
                      <Poster url={r.poster_url} />
                      <div style={{ minWidth: 0 }}>
                        <h4>
                          {r.title} <span className="hint num">{r.year ?? ''}</span>
                        </h4>
                        <p>{r.overview}</p>
                      </div>
                      <span style={{ display: 'flex', gap: 8, alignItems: 'center' }}>
                        <span className="pill">{r.media === 'tv' ? 'TV' : 'Movie'}</span>
                        {current ? <span className="pill accent">Current</span> : <span className="btn small">Match</span>}
                      </span>
                    </button>
                  );
                })}
              </div>
            </>
          ) : (
            <div className="form-grid">
              <label className="field span-4">
                <span>Title</span>
                <input className="input" value={form.title} onChange={(e) => set({ title: e.target.value })} />
              </label>
              <label className="field span-2">
                <span>Year</span>
                <input className="input num" value={form.year} onChange={(e) => set({ year: e.target.value })} inputMode="numeric" />
              </label>
              <div className="field span-3">
                <span>Type</span>
                <div className="seg" style={{ alignSelf: 'flex-start' }}>
                  {(['movie', 'tv', 'other'] as const).map((k) => (
                    <button
                      key={k}
                      className={form.media_type === k ? 'on' : ''}
                      onClick={() => set({ media_type: k, category: form.category === DEFAULT_CATEGORY[form.media_type] ? DEFAULT_CATEGORY[k] : form.category })}
                    >
                      {{ movie: 'Movie', tv: 'TV episode', other: 'Other' }[k]}
                    </button>
                  ))}
                </div>
              </div>
              {form.media_type === 'tv' && single ? (
                <>
                  <label className="field span-1" style={{ gridColumn: 'span 1' }}>
                    <span>Season</span>
                    <input className="input num" value={form.season} onChange={(e) => set({ season: e.target.value })} inputMode="numeric" />
                  </label>
                  <label className="field" style={{ gridColumn: 'span 2' }}>
                    <span>Episode</span>
                    <input className="input num" value={form.episode} onChange={(e) => set({ episode: e.target.value })} inputMode="numeric" />
                  </label>
                </>
              ) : (
                <div className="span-3" />
              )}
              <label className="field span-3">
                <span>Category</span>
                <CategorySelect value={form.category} onChange={(category) => set({ category })} />
              </label>
              <label className="field span-3">
                <span>Tags</span>
                <input className="input" value={form.tags} onChange={(e) => set({ tags: e.target.value })} placeholder="Comma separated: 4K, Favorites" />
              </label>
              <p className="hint span-6" style={{ margin: 0 }}>
                Hand edits stick: rescans keep them until you reset to the automatic match.
              </p>
            </div>
          )}
          {error && <p className="error-text">{error}</p>}
          {locked > 0 && (
            <p className="hint">
              {locked} more file{locked === 1 ? ' is' : 's are'} on servers that are offline or that this browser doesn't administer; they keep their current match.
            </p>
          )}
        </div>
        <div className="modal-foot">
          <button className="btn ghost danger small" disabled={busy || !editable.length} onClick={() => void removeAll(false)}>
            <Icon name="trash" size={15} /> Remove from library
          </button>
          {item.manual_override && (
            <button className="btn ghost small" disabled={busy} onClick={() => void reset()}>
              Reset to automatic
            </button>
          )}
          <span className="spacer" />
          <button className="btn" onClick={close}>
            Cancel
          </button>
          {tab === 'edit' && (
            <button className="btn primary" disabled={busy || !editable.length} onClick={() => void saveEdits()}>
              <Icon name="check" size={16} /> Save
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
