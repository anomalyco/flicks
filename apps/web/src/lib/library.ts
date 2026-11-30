// The paired servers and their merged library. Every server is fetched at once; one that doesn't
// answer keeps its last catalog (cached in IndexedDB), shown muted, and the rest load normally.

import { load, remove, save } from './device';
import { type Media, type Title, group, merge } from './merge';
import { call, probe } from './net';
import { createStore } from './store';
import type { Entry, Library, Progress, Server } from './types';

export interface ServerStatus {
  state: 'loading' | 'online' | 'offline';
  error?: string;
  latency?: number;
  version?: string;
  libraries: Library[];
}

export interface LibraryState {
  ready: boolean;
  servers: Server[];
  status: Record<string, ServerStatus>;
  catalogs: Map<string, Entry[]>;
  titles: Title[];
  media: Media[];
}

export const library = createStore<LibraryState>({
  ready: false,
  servers: [],
  status: {},
  catalogs: new Map(),
  titles: [],
  media: [],
});

const SERVERS = 'servers';
const catalogEntry = (key: string) => `catalog:${key}`;

function remerge() {
  library.set((s) => {
    const latencies = new Map<string, number>();
    for (const [key, status] of Object.entries(s.status)) if (status.state === 'online') latencies.set(key, status.latency ?? 0);
    const titles = merge(s.servers, s.catalogs, latencies);
    return { ...s, titles, media: group(titles) };
  });
}

function setStatus(key: string, status: Partial<ServerStatus>) {
  library.set((s) => ({
    ...s,
    status: { ...s.status, [key]: { libraries: [], state: 'loading', ...s.status[key], ...status } },
  }));
}

async function persist(servers: Server[]) {
  await save(SERVERS, JSON.stringify(servers));
}

/** Loads saved servers (and the earlier web app's single same-origin server) and refreshes them all. */
export async function start() {
  let servers: Server[] = [];
  try {
    servers = JSON.parse((await load<string>(SERVERS)) ?? '[]') as Server[];
    const legacy = await load<string>('server');
    if (legacy) {
      const old = JSON.parse(legacy) as Omit<Server, 'base'>;
      if (!servers.some((s) => s.key === old.key)) servers.push({ ...old, base: location.origin });
      await persist(servers);
      await remove('server');
    }
  } catch (error) {
    console.warn('flicks: saved servers unreadable', error);
  }
  const catalogs = new Map<string, Entry[]>();
  for (const server of servers) {
    const cached = await load<string>(catalogEntry(server.key)).catch(() => undefined);
    if (cached) catalogs.set(server.key, JSON.parse(cached) as Entry[]);
  }
  library.set((s) => ({ ...s, servers, catalogs, ready: true }));
  remerge();
  await refreshAll();
}

export async function refreshAll() {
  await Promise.all(library.get().servers.map((s) => refresh(s.key)));
}

const PAGE = 200;

/** Probes one server, then fetches its whole catalog and its libraries. */
export async function refresh(key: string) {
  const server = library.get().servers.find((s) => s.key === key);
  if (!server) return;
  setStatus(key, { state: 'loading', error: undefined });
  try {
    const started = performance.now();
    const info = await probe(server.base, undefined, 6000);
    if (info.key !== server.key) throw new Error('A different Flicks server now answers at this address.');
    const latency = performance.now() - started;
    if (info.name !== server.name) await updateServer(key, { name: info.name });
    const current = library.get().servers.find((s) => s.key === key) ?? server;
    const entries: Entry[] = [];
    // At most 10,000 pages (two million files).
    for (let page = 0; page < 10_000; page++) {
      const batch = await call<Entry[]>(current, 'GET', `/items?limit=${PAGE}&offset=${page * PAGE}`, { timeout: 30_000 });
      entries.push(...batch);
      if (batch.length < PAGE) break;
    }
    const libraries = await call<Library[]>(current, 'GET', '/libraries').catch(() => [] as Library[]);
    library.set((s) => ({ ...s, catalogs: new Map(s.catalogs).set(key, entries) }));
    setStatus(key, { state: 'online', latency, version: info.version, libraries });
    save(catalogEntry(key), JSON.stringify(entries)).catch(() => {});
  } catch (error) {
    setStatus(key, { state: 'offline', error: (error as Error).message });
  }
  remerge();
}

export async function addServer(server: Server) {
  const servers = [...library.get().servers.filter((s) => s.key !== server.key), server];
  library.set((s) => ({ ...s, servers }));
  await persist(servers);
  await refresh(server.key);
}

export async function updateServer(key: string, patch: Partial<Server>) {
  const servers = library.get().servers.map((s) => (s.key === key ? { ...s, ...patch } : s));
  library.set((s) => ({ ...s, servers }));
  await persist(servers);
}

export async function forgetServer(key: string) {
  const servers = library.get().servers.filter((s) => s.key !== key);
  library.set((s) => {
    const catalogs = new Map(s.catalogs);
    catalogs.delete(key);
    const status = { ...s.status };
    delete status[key];
    return { ...s, servers, catalogs, status };
  });
  await persist(servers);
  await remove(catalogEntry(key)).catch(() => {});
  remerge();
}

export const serverByKey = (key: string) => library.get().servers.find((s) => s.key === key);

/** Saves progress to every available source of a title; offline ones catch up later. */
export async function saveProgress(title: Title, position: number, played: boolean) {
  const progress: Progress = { position: Math.max(0, Math.round(position)), played, updated_at: Date.now() };
  const { servers, status } = library.get();
  await Promise.all(
    title.sources.map(async (source) => {
      const server = servers.find((s) => s.key === source.server);
      if (!server || status[source.server]?.state !== 'online') return;
      try {
        const stored = await call<Progress | null>(server, 'PUT', `/progress/${source.item.id}`, { json: progress });
        library.set((s) => {
          const entries = s.catalogs.get(source.server);
          if (!entries) return s;
          const next = entries.map((e) => (e.item.id === source.item.id ? { ...e, progress: stored ?? progress } : e));
          return { ...s, catalogs: new Map(s.catalogs).set(source.server, next) };
        });
      } catch (error) {
        console.warn('flicks: progress not saved', error);
      }
    }),
  );
  remerge();
}

/** Replaces one file's item after an edit, without refetching the catalog. */
export function replaceItem(serverKey: string, item: Entry['item']) {
  library.set((s) => {
    const entries = s.catalogs.get(serverKey);
    if (!entries) return s;
    const next = entries.map((e) => (e.item.id === item.id ? { ...e, item: { ...e.item, ...item } } : e));
    return { ...s, catalogs: new Map(s.catalogs).set(serverKey, next) };
  });
  remerge();
}

export function dropItem(serverKey: string, id: number) {
  library.set((s) => {
    const entries = s.catalogs.get(serverKey);
    if (!entries) return s;
    return { ...s, catalogs: new Map(s.catalogs).set(serverKey, entries.filter((e) => e.item.id !== id)) };
  });
  remerge();
}
