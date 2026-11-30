// The upload queue. Dropped files are staged with a guess at what they are; started ones go to the
// chosen server's library folder in signed chunks (`POST /admin/uploads`, `PUT …?offset=`,
// `POST …/finish`), two files at a time. Edits made while a file uploads are applied to its item
// when it finishes.

import { library, refresh, replaceItem } from './library';
import { HttpError, call } from './net';
import { guess } from './parse';
import { createStore } from './store';
import type { Item, MediaType, UploadStart } from './types';

export interface UploadFields {
  media_type: MediaType;
  title: string;
  year: number | null;
  season: number | null;
  episode: number | null;
  category: string;
  tags: string[];
}

export type UploadState = 'staged' | 'queued' | 'uploading' | 'finishing' | 'done' | 'failed' | 'cancelled';

export interface UploadJob {
  id: string;
  file: File;
  fields: UploadFields;
  state: UploadState;
  server?: string;
  folderId?: number;
  sent: number;
  /** Bytes per second, smoothed. */
  speed: number;
  error?: string;
  uploadId?: string;
  target?: string;
  /** Fields you changed before it started: sent with the upload, so the server keeps them. */
  dirty: (keyof UploadFields)[];
  /** Fields changed after the upload was created: patched onto the item when it finishes. */
  later: (keyof UploadFields)[];
  item?: Item;
}

export const uploads = createStore<{ jobs: UploadJob[]; open: boolean }>({ jobs: [], open: false });

export const activeCount = (jobs: UploadJob[]) => jobs.filter((j) => j.state === 'queued' || j.state === 'uploading' || j.state === 'finishing').length;

const controllers = new Map<string, AbortController>();
const CONCURRENT = 2;

function update(id: string, patch: Partial<UploadJob> | ((job: UploadJob) => Partial<UploadJob>)) {
  uploads.set((s) => ({
    ...s,
    jobs: s.jobs.map((j) => (j.id === id ? { ...j, ...(typeof patch === 'function' ? patch(j) : patch) } : j)),
  }));
}

const job = (id: string) => uploads.get().jobs.find((j) => j.id === id);

export function defaultCategory(type: MediaType): string {
  return type === 'tv' ? 'TV Shows' : type === 'movie' ? 'Movies' : 'Other';
}

export function stage(files: File[]) {
  const jobs = files.map((file): UploadJob => {
    const g = guess(file.name);
    return {
      id: crypto.randomUUID(),
      file,
      fields: { ...g, category: defaultCategory(g.media_type), tags: [] },
      state: 'staged',
      sent: 0,
      speed: 0,
      dirty: [],
      later: [],
    };
  });
  uploads.set((s) => ({ jobs: [...s.jobs, ...jobs], open: true }));
}

export function editFields(id: string, patch: Partial<UploadFields>) {
  const keys = Object.keys(patch) as (keyof UploadFields)[];
  update(id, (j) => {
    const created = !!j.uploadId;
    return {
      fields: { ...j.fields, ...patch },
      dirty: created ? j.dirty : [...new Set([...j.dirty, ...keys])],
      later: created ? [...new Set([...j.later, ...keys])] : j.later,
    };
  });
}

export function startAll(server: string, folderId: number) {
  uploads.set((s) => ({
    ...s,
    jobs: s.jobs.map((j) =>
      j.state === 'staged' || j.state === 'failed'
        ? { ...j, state: 'queued', server, folderId, error: undefined, sent: 0, uploadId: undefined, dirty: [...new Set([...j.dirty, ...j.later])], later: [] }
        : j,
    ),
  }));
  pump();
}

export function dismiss(id: string) {
  uploads.set((s) => ({ ...s, jobs: s.jobs.filter((j) => j.id !== id) }));
}

export function clearFinished() {
  uploads.set((s) => ({ ...s, jobs: s.jobs.filter((j) => j.state !== 'done' && j.state !== 'cancelled') }));
}

export async function cancel(id: string) {
  const current = job(id);
  if (!current) return;
  if (current.state === 'staged' || current.state === 'queued') return dismiss(id);
  controllers.get(id)?.abort();
  update(id, { state: 'cancelled', speed: 0 });
  const server = library.get().servers.find((s) => s.key === current.server);
  if (server && current.uploadId) await call(server, 'DELETE', `/admin/uploads/${encodeURIComponent(current.uploadId)}`).catch(() => {});
  pump();
}

function pump() {
  const { jobs } = uploads.get();
  let running = jobs.filter((j) => j.state === 'uploading' || j.state === 'finishing').length;
  for (const j of jobs) {
    if (running >= CONCURRENT) break;
    if (j.state !== 'queued') continue;
    running++;
    update(j.id, { state: 'uploading' });
    run(j.id).finally(pump);
  }
}

/** The edited fields as the server's `Fields` (absent leaves a field to the server's own parse). */
function body(f: UploadFields, keys: (keyof UploadFields)[]): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  const tv = f.media_type === 'tv';
  for (const key of keys) {
    if (key === 'title') {
      if (f.title.trim()) out.title = f.title.trim();
    } else if (key === 'season' || key === 'episode') {
      out[key] = tv ? f[key] : null;
    } else if (key === 'category') out.category = f.category.trim() || null;
    else out[key] = f[key];
  }
  // A type change carries the season and episode it implies.
  if (keys.includes('media_type')) {
    out.season = tv ? f.season : null;
    out.episode = tv ? f.episode : null;
  }
  return out;
}

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

async function run(id: string) {
  const start = job(id);
  const server = library.get().servers.find((s) => s.key === start?.server);
  if (!start || !server || start.folderId == null) return update(id, { state: 'failed', error: 'Pick a server and folder.' });
  const controller = new AbortController();
  controllers.set(id, controller);
  const { signal } = controller;
  try {
    const created = await call<UploadStart>(server, 'POST', '/admin/uploads', {
      json: { folder_id: start.folderId, filename: start.file.name, size: start.file.size, ...body(start.fields, start.dirty) },
      signal,
    });
    // Show what the server made of the name, for every field you didn't set.
    update(id, (j) => {
      const fields = { ...j.fields };
      const p = created.parsed;
      if (!j.dirty.includes('title') && p.title) fields.title = p.title;
      if (!j.dirty.includes('year')) fields.year = p.year;
      if (!j.dirty.includes('season')) fields.season = p.season;
      if (!j.dirty.includes('episode')) fields.episode = p.episode;
      if (!j.dirty.includes('media_type') && p.media_type) {
        if (!j.dirty.includes('category') && fields.category === defaultCategory(fields.media_type)) fields.category = defaultCategory(p.media_type);
        fields.media_type = p.media_type;
      }
      return { uploadId: created.upload_id, target: created.target_relpath, fields };
    });
    const chunk = Math.max(64 * 1024, Math.min(created.chunk_size || 4 << 20, 16 << 20));
    let offset = 0;
    let window: { t: number; bytes: number }[] = [{ t: performance.now(), bytes: 0 }];
    while (offset < start.file.size) {
      const bytes = new Uint8Array(await start.file.slice(offset, offset + chunk).arrayBuffer());
      let reply: { received: number } | undefined;
      for (let attempt = 0; ; attempt++) {
        try {
          reply = await call<{ received: number }>(server, 'PUT', `/admin/uploads/${encodeURIComponent(created.upload_id)}?offset=${offset}`, {
            bytes,
            signal,
            timeout: 120_000,
          });
          break;
        } catch (error) {
          // The server has a different amount: carry on from where it is.
          const expected = error instanceof HttpError && error.status === 409 ? error.body?.expected_offset : undefined;
          if (typeof expected === 'number' && expected >= 0 && expected <= start.file.size && attempt < 3) {
            reply = { received: expected };
            break;
          }
          const permanent = error instanceof HttpError && error.status >= 400 && error.status < 500 && error.status !== 408 && error.status !== 429;
          if (signal.aborted || permanent || attempt >= 3) throw error;
          await sleep(1000 * 2 ** attempt);
        }
      }
      offset = Math.min(start.file.size, reply.received);
      const now = performance.now();
      window = [...window.filter((w) => now - w.t < 4000), { t: now, bytes: offset }];
      const first = window[0]!;
      const rate = now > first.t ? ((offset - first.bytes) / (now - first.t)) * 1000 : 0;
      update(id, { sent: offset, speed: rate });
    }
    update(id, { state: 'finishing', speed: 0 });
    let { item } = await call<{ item: Item }>(server, 'POST', `/admin/uploads/${encodeURIComponent(created.upload_id)}/finish`, {
      signal,
      timeout: 120_000,
    });
    const finished = job(id);
    if (finished?.later.length) {
      ({ item } = await call<{ item: Item }>(server, 'PATCH', `/admin/items/${item.id}`, { json: body(finished.fields, finished.later) }));
    }
    update(id, { state: 'done', item, sent: start.file.size });
    replaceItem(server.key, item);
    void refresh(server.key);
  } catch (error) {
    if (job(id)?.state === 'cancelled') return;
    update(id, { state: 'failed', error: (error as Error).message, speed: 0 });
  } finally {
    controllers.delete(id);
  }
}
