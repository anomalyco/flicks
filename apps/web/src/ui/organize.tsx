// Organize: titles that need a match or a category, with batch categorization.

import { useMemo, useState } from 'react';
import { library } from '../lib/library';
import { DEFAULT_CATEGORY, type Media } from '../lib/merge';
import type { ItemPatch, MediaType } from '../lib/types';
import { Art } from './common';
import { BASE_CATEGORIES, CategorySelect, patchAll, targets } from './fixmatch';
import { Icon } from './icons';
import { href } from './router';
import { openModal, toast } from './ui';

type Filter = 'unmatched' | 'uncategorized' | 'all';

export function Organize() {
  const { media, servers } = library.use();
  const [filter, setFilter] = useState<Filter>('unmatched');
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [category, setCategory] = useState('Movies');
  const [type, setType] = useState<MediaType | ''>('');
  const [tag, setTag] = useState('');
  const [busy, setBusy] = useState(false);

  const rows = useMemo(() => {
    const list = media.filter((m) =>
      filter === 'unmatched' ? !m.matched : filter === 'uncategorized' ? !m.titles.some((t) => t.sources.some((s) => s.item.category)) : true,
    );
    return list.sort((a, b) => Number(a.matched) - Number(b.matched) || a.title.localeCompare(b.title));
  }, [media, filter]);

  const toggle = (id: string) =>
    setSelected((s) => {
      const next = new Set(s);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  const chosen = rows.filter((m) => selected.has(m.id));

  const apply = async () => {
    const list = chosen.flatMap((m) => targets(m).editable);
    if (!list.length) return toast('None of those are on an online server you administer.', true);
    const patch: ItemPatch = { category };
    if (type) patch.media_type = type;
    setBusy(true);
    try {
      const n = await patchAll(list, (t) => {
        const tags = tag.trim() ? [...new Set([...(t.item.tags ?? []), tag.trim()])] : undefined;
        return { ...patch, ...(tags ? { tags } : {}) };
      });
      toast(`Categorized ${chosen.length} title${chosen.length === 1 ? '' : 's'} (${n} files) as ${category}.`);
      setSelected(new Set());
    } catch (e) {
      toast((e as Error).message, true);
    } finally {
      setBusy(false);
    }
  };

  const serverNames = (m: Media) => m.servers.map((k) => servers.find((s) => s.key === k)?.name ?? '?').join(', ');
  const all = rows.length > 0 && rows.every((m) => selected.has(m.id));

  return (
    <div className="page" style={{ paddingBottom: chosen.length ? 0 : undefined }}>
      <div className="page-head">
        <h1>Organize</h1>
        <span className="count num">{rows.length}</span>
        <span className="spacer" />
        <div className="seg">
          {(['unmatched', 'uncategorized', 'all'] as Filter[]).map((f) => (
            <button key={f} className={filter === f ? 'on' : ''} onClick={() => setFilter(f)}>
              {{ unmatched: 'Needs match', uncategorized: 'Uncategorized', all: 'Everything' }[f]}
            </button>
          ))}
        </div>
      </div>
      {rows.length === 0 ? (
        <div className="empty">
          <Icon name="check" size={28} />
          <h2>{filter === 'unmatched' ? 'Everything is matched' : 'Nothing to organize'}</h2>
          {filter === 'unmatched' ? 'Every title on every server has a TMDB match.' : 'Every title has a category.'}
        </div>
      ) : (
        <>
          <div className="org head">
            <input type="checkbox" className="check" checked={all} onChange={() => setSelected(all ? new Set() : new Set(rows.map((m) => m.id)))} aria-label="Select all" />
            <span />
            <span>Title</span>
            <span>Year</span>
            <span>Type</span>
            <span>Category</span>
            <span>Servers</span>
            <span />
          </div>
          {rows.map((m) => (
            <div key={m.id} className={`org ${selected.has(m.id) ? 'sel' : ''} ${m.available ? '' : 'muted-item'}`}>
              <input type="checkbox" className="check" checked={selected.has(m.id)} onChange={() => toggle(m.id)} aria-label={`Select ${m.title}`} />
              <div className="thumb">
                <Art server={m.lead.origin.server} name={m.lead.item.poster} />
              </div>
              <a className="ttl" href={href('m', m.id)}>
                {m.title}
                <div className="cell" style={{ fontSize: 12, fontWeight: 400 }}>
                  {m.titles.length > 1 ? `${m.titles.length} episodes` : (m.lead.sources[0]?.item.container.toUpperCase() ?? '')}
                </div>
              </a>
              <span className="cell num">{m.year ?? '–'}</span>
              <span className="cell">{{ movie: 'Movie', tv: 'TV', other: 'Other' }[m.kind]}</span>
              <span className="cell">{m.category}</span>
              <span className="cell">{serverNames(m)}</span>
              <span style={{ display: 'flex', gap: 6, justifyContent: 'flex-end', alignItems: 'center' }}>
                {!m.matched && <span className="pill accent">Unmatched</span>}
                <button className="icon-btn small" title="Fix match" onClick={() => openModal({ kind: 'fix', media: m.id })}>
                  <Icon name="wand" size={16} />
                </button>
              </span>
            </div>
          ))}
        </>
      )}
      {chosen.length > 0 && (
        <div className="batch">
          <span className="count num">{chosen.length} selected</span>
          <select className="input" style={{ width: 130 }} value={type} onChange={(e) => {
            const t = e.target.value as MediaType | '';
            setType(t);
            if (t && BASE_CATEGORIES.includes(category) && Object.values(DEFAULT_CATEGORY).includes(category)) setCategory(DEFAULT_CATEGORY[t]);
          }}>
            <option value="">Keep type</option>
            <option value="movie">Movie</option>
            <option value="tv">TV</option>
            <option value="other">Other</option>
          </select>
          <div style={{ width: 170 }}>
            <CategorySelect value={category} onChange={setCategory} />
          </div>
          <input className="input" style={{ width: 160 }} value={tag} onChange={(e) => setTag(e.target.value)} placeholder="Add tag (optional)" />
          <span style={{ flex: 1 }} />
          <button className="btn ghost" onClick={() => setSelected(new Set())}>
            Clear
          </button>
          {chosen.length === 1 && (
            <button className="btn" onClick={() => openModal({ kind: 'fix', media: chosen[0]!.id })}>
              <Icon name="wand" size={16} /> Fix match
            </button>
          )}
          <button className="btn primary" disabled={busy} onClick={() => void apply()}>
            <Icon name="check" size={16} /> Apply to {chosen.length}
          </button>
        </div>
      )}
    </div>
  );
}
