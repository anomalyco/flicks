import { useEffect, useMemo, useState } from 'react';
import { bytes, clock, speed } from '../lib/format';
import { library } from '../lib/library';
import { call } from '../lib/net';
import { VIDEO_EXTENSIONS, isVideo } from '../lib/parse';
import type { Folder, MediaType } from '../lib/types';
import { type UploadJob, cancel, clearFinished, defaultCategory, dismiss, editFields, stage, startAll, uploads } from '../lib/uploads';
import { CategorySelect } from './fixmatch';
import { Icon } from './icons';
import { toast } from './ui';

/** Files from a drop or picker: the videos are staged, the rest named and skipped. */
export function takeFiles(files: File[]) {
  const videos = files.filter((f) => isVideo(f.name));
  const skipped = files.length - videos.length;
  if (skipped) toast(`Skipped ${skipped} file${skipped === 1 ? '' : 's'} that ${skipped === 1 ? "isn't" : "aren't"} video (${VIDEO_EXTENSIONS.join(', ')}).`, true);
  if (videos.length) stage(videos);
}

const num = (v: string) => (v.trim() === '' || Number.isNaN(Number(v)) ? null : Math.max(0, Math.round(Number(v))));

function JobRow({ job }: { job: UploadJob }) {
  const f = job.fields;
  const busy = job.state === 'uploading' || job.state === 'finishing';
  const editable = job.state !== 'done' && job.state !== 'cancelled';
  const pct = job.file.size ? (job.sent / job.file.size) * 100 : 0;
  const eta = job.speed > 0 ? (job.file.size - job.sent) / job.speed : NaN;
  const setType = (t: MediaType) =>
    editFields(job.id, { media_type: t, ...(f.category === defaultCategory(f.media_type) ? { category: defaultCategory(t) } : {}) });
  return (
    <div className="job">
      <div className="job-top">
        <Icon name="file" size={16} />
        <span className="name" title={job.file.name}>
          {job.file.name}
        </span>
        <span className="size num">{bytes(job.file.size)}</span>
        <span className={`state ${job.state}`}>
          {{ staged: 'Ready', queued: 'Queued', uploading: 'Uploading', finishing: 'Matching', done: 'Added', failed: 'Failed', cancelled: 'Cancelled' }[job.state]}
        </span>
        <button
          className="icon-btn small"
          title={busy ? 'Cancel upload' : 'Remove from list'}
          aria-label={busy ? 'Cancel upload' : 'Remove'}
          onClick={() => (busy || job.state === 'queued' ? void cancel(job.id) : dismiss(job.id))}
        >
          <Icon name="x" size={15} />
        </button>
      </div>
      {editable && (
        <div className="job-fields">
          <div className="seg">
            {(['movie', 'tv', 'other'] as const).map((t) => (
              <button key={t} className={f.media_type === t ? 'on' : ''} onClick={() => setType(t)}>
                {{ movie: 'Movie', tv: 'TV', other: 'Other' }[t]}
              </button>
            ))}
          </div>
          <input className="input tight" value={f.title} onChange={(e) => editFields(job.id, { title: e.target.value })} placeholder="Title" aria-label="Title" />
          <input className="input tight num" value={f.year ?? ''} onChange={(e) => editFields(job.id, { year: num(e.target.value) })} placeholder="Year" aria-label="Year" inputMode="numeric" />
          <div className={`row2 ${f.media_type === 'tv' ? '' : 'movie'}`}>
            {f.media_type === 'tv' && (
              <>
                <input className="input tight num" value={f.season ?? ''} onChange={(e) => editFields(job.id, { season: num(e.target.value) })} placeholder="Season" aria-label="Season" inputMode="numeric" />
                <input className="input tight num" value={f.episode ?? ''} onChange={(e) => editFields(job.id, { episode: num(e.target.value) })} placeholder="Episode" aria-label="Episode" inputMode="numeric" />
              </>
            )}
            <CategorySelect className="tight" value={f.category} onChange={(category) => editFields(job.id, { category })} />
          </div>
        </div>
      )}
      {job.state !== 'staged' && (
        <div className="job-progress">
          <div className={`track ${job.state}`}>
            <i style={{ width: `${job.state === 'done' ? 100 : pct}%` }} />
          </div>
          <div className="job-stats">
            <span>{job.state === 'done' ? '100%' : `${pct.toFixed(pct < 10 ? 1 : 0)}%`}</span>
            {job.state === 'uploading' && job.speed > 0 && (
              <>
                <span>{speed(job.speed)}</span>
                <span>{clock(eta)} left</span>
              </>
            )}
            <span className="spacer" />
            {job.error ? <span className="error-text" style={{ fontSize: 12 }}>{job.error}</span> : job.target && <span className="path" title={job.target}>→ {job.target}</span>}
          </div>
        </div>
      )}
    </div>
  );
}

export function UploadDrawer() {
  const { jobs } = uploads.use();
  const { servers, status } = library.use();
  const admins = servers.filter((s) => s.admin);
  const [server, setServer] = useState(() => admins.find((s) => status[s.key]?.state === 'online')?.key ?? admins[0]?.key ?? '');
  const [folders, setFolders] = useState<Folder[] | null>(null);
  const [folder, setFolder] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);
  const close = () => uploads.set((s) => ({ ...s, open: false }));

  useEffect(() => {
    const target = servers.find((s) => s.key === server);
    setFolders(null);
    setError(null);
    if (!target) return;
    let live = true;
    call<Folder[]>(target, 'GET', '/admin/folders')
      .then((list) => {
        if (!live) return;
        setFolders(list);
        setFolder((f) => (list.some((x) => x.id === f) ? f : (list[0]?.id ?? null)));
      })
      .catch((e: Error) => live && setError(e.message));
    return () => {
      live = false;
    };
  }, [server]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    const key = (e: KeyboardEvent) => e.key === 'Escape' && close();
    window.addEventListener('keydown', key);
    return () => window.removeEventListener('keydown', key);
  }, []);

  const staged = jobs.filter((j) => j.state === 'staged' || j.state === 'failed');
  const total = useMemo(() => staged.reduce((n, j) => n + j.file.size, 0), [staged]);
  const finished = jobs.some((j) => j.state === 'done' || j.state === 'cancelled');
  const pick = () => {
    const input = document.createElement('input');
    input.type = 'file';
    input.multiple = true;
    input.accept = VIDEO_EXTENSIONS.map((e) => `.${e}`).join(',');
    input.onchange = () => takeFiles([...(input.files ?? [])]);
    input.click();
  };

  return (
    <aside className="drawer" aria-label="Uploads">
      <div className="drawer-head">
        <h2>Upload</h2>
        <button className="btn small" onClick={pick}>
          <Icon name="plus" size={15} /> Add files
        </button>
        <button className="icon-btn" onClick={close} aria-label="Close uploads">
          <Icon name="x" />
        </button>
      </div>
      {admins.length ? (
        <div className="target">
          <label className="field">
            <span>Server</span>
            <select className="input" value={server} onChange={(e) => setServer(e.target.value)}>
              {admins.map((s) => (
                <option key={s.key} value={s.key} disabled={status[s.key]?.state === 'offline'}>
                  {s.name}
                  {status[s.key]?.state === 'offline' ? ' (offline)' : ''}
                </option>
              ))}
            </select>
          </label>
          <label className="field">
            <span>Library folder</span>
            <select className="input" value={folder ?? ''} onChange={(e) => setFolder(Number(e.target.value))} disabled={!folders?.length}>
              {!folders && <option>{error ? 'Unavailable' : 'Loading…'}</option>}
              {folders?.length === 0 && <option>No folders yet</option>}
              {folders?.map((f) => (
                <option key={f.id} value={f.id} title={f.path}>
                  {f.name || f.path}
                </option>
              ))}
            </select>
          </label>
          {error && <p className="error-text" style={{ gridColumn: '1 / -1', margin: 0 }}>{error}</p>}
          {folders?.length === 0 && <p className="hint" style={{ gridColumn: '1 / -1', margin: 0 }}>Add a library folder in this server's settings first.</p>}
        </div>
      ) : (
        <p className="hint" style={{ padding: '16px 22px', margin: 0, borderBottom: '1px solid var(--line)' }}>
          Uploading needs a server this browser is an admin of. Pair one with an admin link.
        </p>
      )}
      <div className="jobs">
        {jobs.length === 0 ? (
          <div className="drop-zone">
            <Icon name="upload" size={26} />
            <p>
              <b>Drop video files anywhere</b>
              <br />
              or <a href="#" onClick={(e) => (e.preventDefault(), pick())} style={{ color: 'var(--accent)' }}>choose files</a>. MKV, MP4, M4V, MOV, WebM, TS and AVI.
            </p>
          </div>
        ) : (
          jobs.map((j) => <JobRow key={j.id} job={j} />)
        )}
      </div>
      <div className="drawer-foot">
        {finished && (
          <button className="btn ghost small" onClick={clearFinished}>
            Clear finished
          </button>
        )}
        <span className="spacer" />
        <span className="hint num">{staged.length ? `${staged.length} file${staged.length === 1 ? '' : 's'} · ${bytes(total)}` : ''}</span>
        <button className="btn primary" disabled={!staged.length || folder == null || !server} onClick={() => folder != null && startAll(server, folder)}>
          <Icon name="upload" size={16} /> Upload{staged.length ? ` ${staged.length}` : ''}
        </button>
      </div>
    </aside>
  );
}

/** The full-window target while files are dragged over the page. */
export function DropOverlay() {
  const { servers } = library.use();
  const target = servers.find((s) => s.admin);
  return (
    <div className="dropover">
      <div>
        <Icon name="upload" size={40} />
        <h2>Drop to upload</h2>
        <p>{target ? `Videos go to a library folder on the server you pick next.` : 'Connect a server you administer to upload.'}</p>
        <p className="hint">{VIDEO_EXTENSIONS.map((e) => e.toUpperCase()).join(' · ')}</p>
      </div>
    </div>
  );
}
