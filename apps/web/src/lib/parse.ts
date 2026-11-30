// A quick look at a dropped file's name, so the upload list can show (and let you fix) what it is
// before the server parses it for real.

import type { MediaType } from './types';

export const VIDEO_EXTENSIONS = ['mkv', 'mp4', 'm4v', 'mov', 'webm', 'ts', 'avi'];

export function isVideo(name: string): boolean {
  return VIDEO_EXTENSIONS.includes(name.split('.').pop()?.toLowerCase() ?? '');
}

export interface Guess {
  media_type: MediaType;
  title: string;
  year: number | null;
  season: number | null;
  episode: number | null;
}

const JUNK =
  /\b(2160p|1080p|720p|480p|4k|uhd|hdr10?|dv|bluray|blu-ray|bdrip|brrip|web-?dl|webrip|web|hdtv|dvdrip|remux|x26[45]|h\.?26[45]|hevc|avc|av1|aac|ac3|eac3|ddp?5\.?1|dts|atmos|proper|repack|extended|unrated|imax)\b.*$/i;

function tidy(text: string): string {
  return text
    .replace(/[[(][^\])]*[\])]/g, ' ')
    .replace(JUNK, '')
    .replace(/\s+-\s*$/, '')
    .replace(/\s+/g, ' ')
    .trim();
}

export function guess(filename: string): Guess {
  const base = filename.replace(/\.[^.]+$/, '');
  const text = base.replace(/[._]+/g, ' ').replace(/\s+/g, ' ').trim();

  const tv = text.match(/^(.*?)[\s-]*\bS(\d{1,2})\s?E(\d{1,3})\b/i) ?? text.match(/^(.*?)[\s-]*\b(\d{1,2})x(\d{2,3})\b/i);
  if (tv) {
    let title = tv[1] ?? '';
    const year = title.match(/[\s(]((?:19|20)\d{2})\)?\s*$/);
    if (year) title = title.slice(0, year.index);
    return {
      media_type: 'tv',
      title: tidy(title) || 'Untitled',
      year: year ? Number(year[1]) : null,
      season: Number(tv[2]),
      episode: Number(tv[3]),
    };
  }

  // The last year that has a title before it ("2001 A Space Odyssey 1968" is 1968).
  let best: { title: string; year: number } | null = null;
  for (const m of text.matchAll(/[\s([]((?:19|20)\d{2})[)\]]?(?=\s|$)/g)) {
    const title = tidy(text.slice(0, m.index));
    if (title) best = { title, year: Number(m[1]) };
  }
  if (best) return { media_type: 'movie', title: best.title, year: best.year, season: null, episode: null };
  return { media_type: 'movie', title: tidy(text) || base, year: null, season: null, episode: null };
}
