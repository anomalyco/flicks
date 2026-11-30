// One library from every paired server, merged as flicks_client::merge does: files are the same
// title when TMDB says so (a movie's id; a series id with season and episode), or, unmatched, by
// parsed title, year, season and episode. The best source plays: on a server that answered, the
// most pixels, then the largest file, then the lowest latency.

import type { Entry, Item, MediaType, Progress, Server } from './types';

export interface Source {
  server: string;
  serverName: string;
  item: Item;
  progress: Progress | null;
  /** The server answered on the last refresh; otherwise this is from its cached catalog. */
  available: boolean;
  /** Milliseconds the `/info` probe took. */
  latency: number | null;
}

/** One file-level title (a movie, or one episode), merged across servers. */
export interface Title {
  key: string;
  /** The facts to show: the best source's, or the first's when none is available. */
  item: Item;
  /** Where `item` (and its artwork) comes from. */
  origin: Source;
  sources: Source[];
  progress: Progress | null;
}

const CLOCK_SKEW_MS = 60_000;
const current = (p: Progress | null) => (p && p.updated_at <= Date.now() + CLOCK_SKEW_MS ? p : null);

export const normalize = (title: string) => [...title.toLowerCase()].filter((c) => /[\p{L}\p{N}]/u.test(c)).join('');

const tmdbKey = (i: Item) => (i.tmdb_id == null ? null : `t|${i.tmdb_media}|${i.tmdb_id}|${i.season}|${i.episode}`);
const nameKey = (i: Item, server: string) => {
  const title = normalize(i.title);
  return title ? `n|${title}|${i.year}|${i.season}|${i.episode}` : `f|${server}|${i.id}`;
};
const yearless = (key: string) => {
  const [kind, title, year, season, episode] = key.split('|');
  return kind === 'n' && year !== 'null' ? `n|${title}|null|${season}|${episode}` : null;
};

export function bestSource(sources: Source[]): Source | undefined {
  const pixels = (s: Source) => (s.item.width ?? 0) * (s.item.height ?? 0);
  let best: Source | undefined;
  for (const s of sources) {
    if (!s.available) continue;
    if (
      !best ||
      pixels(s) > pixels(best) ||
      (pixels(s) === pixels(best) && (s.item.size > best.item.size || (s.item.size === best.item.size && (s.latency ?? 1e9) < (best.latency ?? 1e9))))
    )
      best = s;
  }
  return best;
}

const newest = (sources: Source[]) =>
  sources.reduce<Progress | null>((n, s) => (s.progress && (!n || s.progress.updated_at > n.updated_at) ? s.progress : n), null);

export function merge(servers: Server[], catalogs: Map<string, Entry[]>, latencies: Map<string, number>): Title[] {
  const sources: Source[] = servers.flatMap((server) =>
    (catalogs.get(server.key) ?? []).map((entry) => ({
      server: server.key,
      serverName: server.name,
      item: entry.item,
      progress: current(entry.progress),
      available: latencies.has(server.key),
      latency: latencies.get(server.key) ?? null,
    })),
  );
  // Matched files first, so an unmatched copy of a matched title joins it by name.
  sources.sort((a, b) => Number(a.item.tmdb_id == null) - Number(b.item.tmdb_id == null));

  const titles: { key: string; sources: Source[] }[] = [];
  const byKey = new Map<string, number>();
  const byYearless = new Map<string, number | null>();
  for (const source of sources) {
    const name = nameKey(source.item, source.server);
    const tmdb = tmdbKey(source.item);
    const key = tmdb ?? name;
    let at = byKey.get(key);
    if (at === undefined && !tmdb) at = byYearless.get(name) ?? undefined;
    if (at === undefined) {
      titles.push({ key, sources: [] });
      at = titles.length - 1;
    }
    const alias = tmdb ? yearless(name) : null;
    if (alias) {
      const seen = byYearless.get(alias);
      byYearless.set(alias, seen === undefined || seen === at ? at : null);
    }
    if (!byKey.has(key)) byKey.set(key, at);
    if (!byKey.has(name)) byKey.set(name, at);
    titles[at]?.sources.push(source);
  }
  const order = new Map(servers.map((s, i) => [s.key, i]));
  return titles
    .map(({ key, sources }) => {
      sources.sort((a, b) => (order.get(a.server) ?? 0) - (order.get(b.server) ?? 0));
      const origin = bestSource(sources) ?? sources[0]!;
      return { key, item: origin.item, origin, sources, progress: newest(sources) };
    })
    .sort(
      (a, b) =>
        a.item.title.toLowerCase().localeCompare(b.item.title.toLowerCase()) ||
        (a.item.year ?? 0) - (b.item.year ?? 0) ||
        (a.item.season ?? 0) - (b.item.season ?? 0) ||
        (a.item.episode ?? 0) - (b.item.episode ?? 0),
    );
}

/** What the library shows as one poster: a movie (one title) or a show (its episodes). */
export interface Media {
  id: string;
  kind: MediaType;
  title: string;
  year: number | null;
  /** The title whose artwork and synopsis represent it. */
  lead: Title;
  titles: Title[];
  servers: string[];
  available: boolean;
  /** Unix seconds of the newest file. */
  addedAt: number;
  category: string;
  tags: string[];
  matched: boolean;
}

export function kindOf(item: Item): MediaType {
  if (item.media_type) return item.media_type;
  if (item.tmdb_media === 'tv' || item.season != null || item.episode != null) return 'tv';
  return 'movie';
}

export const DEFAULT_CATEGORY: Record<MediaType, string> = { movie: 'Movies', tv: 'TV Shows', other: 'Other' };

/** Groups episodes into shows (by TMDB series id, or name when unmatched) and keeps movies as they are. */
export function group(titles: Title[]): Media[] {
  const groups = new Map<string, Title[]>();
  for (const title of titles) {
    const kind = kindOf(title.item);
    const id =
      kind === 'tv'
        ? title.item.tmdb_id != null && title.item.tmdb_media === 'tv'
          ? `tv:${title.item.tmdb_id}`
          : `tvn:${normalize(title.item.title) || title.key}`
        : `${kind}:${title.key}`;
    groups.set(id, [...(groups.get(id) ?? []), title]);
  }
  // An unmatched show joins the one matched show with its name.
  const matchedByName = new Map<string, string | null>();
  for (const [id, list] of groups) {
    if (!id.startsWith('tv:')) continue;
    const name = normalize(list[0]!.item.title);
    matchedByName.set(name, matchedByName.has(name) ? null : id);
  }
  for (const [id, list] of [...groups]) {
    if (!id.startsWith('tvn:')) continue;
    const target = matchedByName.get(id.slice(4));
    if (target) {
      groups.get(target)!.push(...list);
      groups.delete(id);
    }
  }
  return [...groups].map(([id, list]) => {
    list.sort((a, b) => (a.item.season ?? 0) - (b.item.season ?? 0) || (a.item.episode ?? 0) - (b.item.episode ?? 0));
    const lead = list.find((t) => t.item.tmdb_id != null && t.item.poster) ?? list.find((t) => t.item.poster) ?? list[0]!;
    const items = list.flatMap((t) => t.sources.map((s) => s.item));
    const kind = kindOf(lead.item);
    return {
      id,
      kind,
      title: lead.item.title,
      year: kind === 'tv' ? Math.min(...list.map((t) => t.item.year ?? 9999)) : lead.item.year,
      lead,
      titles: list,
      servers: [...new Set(list.flatMap((t) => t.sources.map((s) => s.server)))],
      available: list.some((t) => t.sources.some((s) => s.available)),
      addedAt: Math.max(...items.map((i) => i.added_at)),
      category: items.find((i) => i.category)?.category ?? DEFAULT_CATEGORY[kind],
      tags: [...new Set(items.flatMap((i) => i.tags ?? []))],
      matched: list.every((t) => t.item.tmdb_id != null),
    } satisfies Media;
  }).map((m) => ({ ...m, year: m.year === 9999 ? null : m.year }));
}
