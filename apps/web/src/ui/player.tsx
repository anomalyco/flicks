// In-browser playback over the server's HLS: a signed `POST /hls/{id}/token` grants a five-minute
// URL (`/hls/{id}/master.m3u8?token=…`) that needs no signature. hls.js plays it where the browser
// has Media Source Extensions (it swaps in a fresh token on every request, so long films outlive
// the grant); Safari plays it natively. Progress is saved on pause, seek and close.

import type Hls from 'hls.js';
import { useEffect, useRef, useState } from 'react';
import { episodeCode } from '../lib/format';
import { library, saveProgress } from '../lib/library';
import { bestSource } from '../lib/merge';
import { call } from '../lib/net';
import type { HlsGrant } from '../lib/types';
import { Icon } from './icons';
import { ui } from './ui';

const isSafari = () => /^((?!chrome|android|crios|fxios).)*safari/i.test(navigator.userAgent);

export function Player({ titleKey }: { titleKey: string }) {
  const title = library.get().titles.find((t) => t.key === titleKey);
  const video = useRef<HTMLVideoElement>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const source = title ? bestSource(title.sources) : undefined;

  useEffect(() => {
    const el = video.current;
    if (!title || !source || !el) return setError('Every server with this title is offline.');
    const server = library.get().servers.find((s) => s.key === source.server);
    if (!server) return setError('That server was removed.');
    const abs = (url: string) => (server.base === location.origin ? url : server.base + url);
    let hls: Hls | null = null;
    let token = '';
    let renew: ReturnType<typeof setInterval> | undefined;
    let closed = false;
    let lastSaved = -1;

    const grant = async () => {
      const g = await call<HlsGrant>(server, 'POST', `/hls/${source.item.id}/token`);
      token = new URL(g.url, location.origin).searchParams.get('token') ?? '';
      return g;
    };
    const save = () => {
      if (!el.duration || !Number.isFinite(el.duration)) return;
      const position = Math.round(el.currentTime * 1000);
      if (Math.abs(position - lastSaved) < 2000) return;
      lastSaved = position;
      void saveProgress(title, position, el.currentTime / el.duration > 0.92);
    };
    const ended = () => void saveProgress(title, Math.round(el.duration * 1000), true);
    el.addEventListener('pause', save);
    el.addEventListener('seeked', save);
    el.addEventListener('ended', ended);

    (async () => {
      try {
        const first = await grant();
        if (closed) return;
        const resume = title.progress && !title.progress.played ? title.progress.position / 1000 : 0;
        const { default: HlsJs } = isSafari() ? { default: null } : await import('hls.js');
        if (HlsJs?.isSupported()) {
          renew = setInterval(() => void grant().catch(() => {}), 4 * 60_000);
          hls = new HlsJs({
            enableWorker: false,
            startPosition: resume > 10 ? resume : -1,
            xhrSetup: (xhr, url) => {
              const u = new URL(url);
              if (u.searchParams.has('token')) u.searchParams.set('token', token);
              xhr.open('GET', u.toString(), true);
            },
          });
          hls.on(HlsJs.Events.ERROR, (_, data) => {
            if (data.fatal) setError(`Playback failed (${data.details}). The server may not be able to stream this file to a browser.`);
          });
          hls.loadSource(abs(first.url));
          hls.attachMedia(el);
        } else if (el.canPlayType('application/vnd.apple.mpegurl')) {
          el.src = abs(first.url);
          if (resume > 10) el.addEventListener('loadedmetadata', () => (el.currentTime = resume), { once: true });
        } else {
          throw new Error("This browser can't play HLS video.");
        }
        el.addEventListener('playing', () => setLoading(false), { once: true });
        await el.play().catch(() => setLoading(false));
      } catch (e) {
        setError((e as Error).message);
      }
    })();

    return () => {
      closed = true;
      save();
      clearInterval(renew);
      el.removeEventListener('pause', save);
      el.removeEventListener('seeked', save);
      el.removeEventListener('ended', ended);
      hls?.destroy();
      el.removeAttribute('src');
      el.load();
    };
  }, [titleKey]); // eslint-disable-line react-hooks/exhaustive-deps

  const close = () => ui.set((s) => ({ ...s, playing: null }));
  useEffect(() => {
    const key = (e: KeyboardEvent) => e.key === 'Escape' && close();
    window.addEventListener('keydown', key);
    return () => window.removeEventListener('keydown', key);
  }, []);

  const item = title?.item;
  return (
    <div className="player" role="dialog" aria-label="Player">
      <div className="player-top">
        <button className="icon-btn" onClick={close} aria-label="Close player">
          <Icon name="back" />
        </button>
        <div>
          <div className="t">{item?.title}</div>
          <div className="s">
            {item?.episode != null ? `${episodeCode(item)}${item.episode_title ? ` · ${item.episode_title}` : ''} · ` : ''}
            {source?.serverName}
          </div>
        </div>
      </div>
      <video ref={video} controls playsInline />
      {(error || loading) && <div className="msg">{error ?? 'Starting…'}</div>}
    </div>
  );
}
