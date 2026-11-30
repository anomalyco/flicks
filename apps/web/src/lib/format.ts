import type { Item } from './types';

export function runtime(ms: number | null | undefined): string {
  if (!ms || ms <= 0) return '';
  if (ms < 60_000) return `${Math.max(1, Math.round(ms / 1000))}s`;
  const minutes = Math.round(ms / 60_000);
  const h = Math.floor(minutes / 60);
  return h ? `${h}h ${minutes % 60}m` : `${minutes}m`;
}

export function bytes(n: number): string {
  if (n < 1024) return `${n} B`;
  const units = ['KB', 'MB', 'GB', 'TB'];
  let value = n / 1024;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  return `${value >= 100 ? value.toFixed(0) : value.toFixed(1)} ${units[unit]}`;
}

export const speed = (bytesPerSecond: number) => `${(bytesPerSecond / 1_048_576).toFixed(1)} MB/s`;

export function clock(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 0) return '–';
  const s = Math.round(seconds);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = String(s % 60).padStart(2, '0');
  return h ? `${h}:${String(m).padStart(2, '0')}:${ss}` : `${m}:${ss}`;
}

export function resolution(item: Pick<Item, 'width' | 'height'>): string {
  const w = item.width ?? 0;
  const h = item.height ?? 0;
  if (!w && !h) return '';
  if (w >= 3200 || h >= 1800) return '4K';
  if (w >= 1800 || h >= 1000) return '1080p';
  if (w >= 1200 || h >= 700) return '720p';
  return 'SD';
}

export const pad = (n: number | null | undefined) => String(n ?? 0).padStart(2, '0');

export function episodeCode(item: Pick<Item, 'season' | 'episode' | 'episode_end'>): string {
  if (item.episode == null) return item.season != null ? `Season ${item.season}` : '';
  const end = item.episode_end && item.episode_end !== item.episode ? `–E${pad(item.episode_end)}` : '';
  return `S${pad(item.season)}E${pad(item.episode)}${end}`;
}

export function ago(unixSeconds: number): string {
  const days = Math.floor((Date.now() / 1000 - unixSeconds) / 86_400);
  if (days < 1) return 'today';
  if (days === 1) return 'yesterday';
  if (days < 30) return `${days} days ago`;
  return new Date(unixSeconds * 1000).toLocaleDateString(undefined, { month: 'short', day: 'numeric', year: 'numeric' });
}
