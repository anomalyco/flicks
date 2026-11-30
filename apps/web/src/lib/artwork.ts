// Artwork is signed like every request, so it's fetched here and shown from a blob URL. At most six
// fetches run at once: the browser would queue the rest past its connection limit, and a signature
// made before that wait could go stale. The newest 400 images stay cached.

import { useEffect, useState } from 'react';
import { library } from './library';
import { signedFetch } from './net';

const LIMIT = 400;
const cache = new Map<string, string>();
const failed = new Set<string>();
const inflight = new Map<string, Promise<string | null>>();

let free = 6;
const waiting: (() => void)[] = [];
async function slot(): Promise<() => void> {
  if (free > 0) free--;
  else await new Promise<void>((resolve) => waiting.push(resolve));
  return () => {
    const next = waiting.shift();
    if (next) next();
    else free++;
  };
}

function remember(id: string, url: string) {
  cache.set(id, url);
  if (cache.size > LIMIT) {
    const [oldest, old] = cache.entries().next().value as [string, string];
    cache.delete(oldest);
    URL.revokeObjectURL(old);
  }
}

function fetchArtwork(serverKey: string, name: string): Promise<string | null> {
  const id = `${serverKey}|${name}`;
  const hit = cache.get(id);
  if (hit) {
    cache.delete(id);
    cache.set(id, hit);
    return Promise.resolve(hit);
  }
  if (failed.has(id)) return Promise.resolve(null);
  let pending = inflight.get(id);
  if (!pending) {
    pending = (async () => {
      const server = library.get().servers.find((s) => s.key === serverKey);
      if (!server) return null;
      const release = await slot();
      try {
        const response = await signedFetch(server, 'GET', `/artwork/${encodeURIComponent(name)}`, { timeout: 20_000 });
        const url = URL.createObjectURL(await response.blob());
        remember(id, url);
        return url;
      } catch {
        failed.add(id);
        return null;
      } finally {
        release();
        inflight.delete(id);
      }
    })();
    inflight.set(id, pending);
  }
  return pending;
}

/** A blob URL for a server's artwork, or `null` while loading, offline or missing. */
export function useArtwork(serverKey: string | undefined, name: string | null | undefined, enabled = true): string | null {
  const id = serverKey && name ? `${serverKey}|${name}` : '';
  const [url, setUrl] = useState<string | null>(() => (id ? (cache.get(id) ?? null) : null));
  const online = library.use().status[serverKey ?? '']?.state === 'online';
  useEffect(() => {
    if (!id || !serverKey || !name) return setUrl(null);
    const hit = cache.get(id);
    if (hit) return setUrl(hit);
    setUrl(null);
    if (!enabled || !online) return;
    let live = true;
    fetchArtwork(serverKey, name).then((u) => live && setUrl(u));
    return () => {
      live = false;
    };
  }, [id, serverKey, name, enabled, online]);
  return url;
}
