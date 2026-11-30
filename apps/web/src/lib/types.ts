// The server's JSON, as crates/server/src/api.rs and server.rs write it.

export interface Progress {
  /** Milliseconds. */
  position: number;
  played: boolean;
  /** Unix milliseconds. */
  updated_at: number;
}

export type MediaType = 'movie' | 'tv' | 'other';

/** `item_json` in crates/server/src/api.rs: `/items` rows, `/items/{id}`, upload finish and `PATCH` replies. */
export interface Item {
  id: number;
  /** The library folder (`/admin/folders` id) it lives in. Absent from servers before the upload API. */
  folder_id?: number;
  title: string;
  year: number | null;
  season: number | null;
  episode: number | null;
  episode_end: number | null;
  edition: string | null;
  tmdb_id: number | null;
  tmdb_media: string | null;
  poster: string | null;
  backdrop: string | null;
  still: string | null;
  logo: string | null;
  overview: string | null;
  episode_title: string | null;
  episode_overview: string | null;
  /** Unix seconds. */
  added_at: number;
  size: number;
  oshash?: string;
  container: string;
  duration_ms: number | null;
  video_codec: string | null;
  width: number | null;
  height: number | null;
  hdr: string | null;
  category?: string | null;
  tags?: string[];
  /** The edited type, else TMDB's, else `tv` when it has a season or episode, else `movie`. */
  media_type?: MediaType;
  /** Edited by hand: rescans and automatic matching leave it alone. */
  manual_override?: boolean;
}

/** One `GET /items` element. */
export interface Entry {
  item: Item;
  progress: Progress | null;
}

export interface Stream {
  kind: 'audio' | 'subtitle';
  codec: string;
  language: string | null;
  title: string | null;
  channels: number | null;
  default: boolean;
  forced: boolean;
}

/** `GET /items/{id}`. */
export interface ItemDetail {
  item: Item;
  streams: Stream[];
  progress: Progress | null;
}

/** `GET /libraries`. */
export interface Library {
  id: number;
  name: string;
}

/** `GET /admin/folders`. */
export interface Folder {
  id: number;
  path: string;
  name?: string;
}

export interface User {
  id: number;
  name: string;
  admin: boolean;
}

export interface Device {
  id: number;
  user: string;
  name: string;
  key: string;
  created_at: number;
}

/** `POST /admin/pair`. */
export interface Pairing {
  link: string;
  expires_in: number;
}

/** `POST /hls/{id}/token` (crates/server/src/api/hls.rs). */
export interface HlsGrant {
  url: string;
  expires: number;
}

export interface Parsed {
  title: string | null;
  year: number | null;
  season: number | null;
  episode: number | null;
  media_type: MediaType | null;
}

/** `POST /admin/uploads`. */
export interface UploadStart {
  upload_id: string;
  chunk_size: number;
  target_relpath: string;
  parsed: Parsed;
}

export interface TmdbResult {
  tmdb_id: number;
  media: 'movie' | 'tv';
  title: string;
  year: number | null;
  overview: string | null;
  poster_url: string | null;
  backdrop_url: string | null;
}

/** `PATCH /admin/items/{id}`. */
export interface ItemPatch {
  title?: string;
  year?: number | null;
  media_type?: MediaType;
  season?: number | null;
  episode?: number | null;
  category?: string | null;
  tags?: string[];
  tmdb_id?: number;
  tmdb_media?: 'movie' | 'tv';
  reset_override?: boolean;
}

/** A paired server, saved in this browser. */
export interface Server {
  /** The server's compressed public key, base64url. */
  key: string;
  name: string;
  /** `host:port` addresses from the pairing link. */
  addrs: string[];
  /** Where this browser reaches it: an origin like `https://flicks.example.ts.net:8443`. */
  base: string;
  user: string;
  admin: boolean;
}
