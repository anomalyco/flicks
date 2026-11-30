// Requests to a Flicks server, signed exactly as flicks_client::auth signs them:
//
//   Authorization: Flicks <device key> <timestamp> <nonce> <signature>
//   signature over "flicks-req-v1\0" ‖ lp(server key) ‖ lp(method) ‖ lp(path and query) ‖ lp(Range)
//                  ‖ SHA-256(body) ‖ timestamp (u64 BE) ‖ nonce (16 bytes)

import { Message, decode, encode, random, sha256, u64be, utf8 } from './bytes';
import { deviceKey, sign } from './device';
import { verify } from './p256';
import type { Server } from './types';

export class HttpError extends Error {
  constructor(
    readonly status: number,
    message: string,
    /** The JSON body, if there was one (a chunk's 409 carries `expected_offset`). */
    readonly body: Record<string, unknown> | null = null,
  ) {
    super(message);
  }
}

export { send };

export function serverKey(server: Pick<Server, 'key'>): Uint8Array {
  const key = decode(server.key, 33);
  if (!key || key.length !== 33) throw new Error("the saved server's key is malformed");
  return key;
}

/** `fetch`, with network failures said plainly. */
async function send(input: string, init: RequestInit): Promise<Response> {
  try {
    return await fetch(input, init);
  } catch (error) {
    const name = (error as Error).name;
    if (name === 'AbortError' && !(init.signal as AbortSignal | undefined)?.reason?.name?.includes('Timeout')) throw error;
    if (name === 'TimeoutError' || name === 'AbortError') throw new Error("The server didn't answer in time.");
    throw new Error("Not reachable from this browser: it's offline, or its address or HTTPS certificate isn't trusted here.");
  }
}

function url(base: string, path: string): string {
  // Same origin: a relative URL, so no CORS is involved.
  return base === location.origin ? path : base + path;
}

async function failure(response: Response): Promise<HttpError> {
  let message: string | undefined;
  let body: Record<string, unknown> | null = null;
  try {
    body = (await response.json()) as Record<string, unknown>;
    if (typeof body.error === 'string') message = body.error;
  } catch {
    // No JSON body.
  }
  message ??= ({
    401: "This browser isn't paired with the server (or was removed); connect it again.",
    403: 'Only an admin can do that.',
    404: 'Not found on the server.',
    413: 'The server refused a body that large.',
    429: 'The server is busy; try again in a moment.',
  } as Record<number, string>)[response.status] ?? `The server answered ${response.status}.`;
  return new HttpError(response.status, message, body);
}

export interface CallOptions {
  /** A JSON body. */
  json?: unknown;
  /** A raw body (an upload chunk). */
  bytes?: Uint8Array;
  signal?: AbortSignal;
  /** Milliseconds before giving up; default 15 s. */
  timeout?: number;
}

/** A signed request; the raw response for a 2xx, otherwise an `HttpError` with the server's message. */
export async function signedFetch(server: Server, method: string, path: string, options: CallOptions = {}): Promise<Response> {
  const body = options.bytes ?? (options.json === undefined ? new Uint8Array() : utf8(JSON.stringify(options.json)));
  const device = await deviceKey();
  const timestamp = Math.floor(Date.now() / 1000);
  const nonce = random(16);
  const message = new Message('flicks-req-v1')
    .field(serverKey(server))
    .field(utf8(method))
    .field(utf8(path))
    .field(new Uint8Array())
    .fixed(await sha256(body))
    .fixed(u64be(timestamp))
    .fixed(nonce)
    .bytes();
  const signature = await sign(message);
  const headers: Record<string, string> = {
    Authorization: `Flicks ${encode(device)} ${timestamp} ${encode(nonce)} ${encode(signature)}`,
  };
  if (options.bytes) headers['Content-Type'] = 'application/octet-stream';
  else if (options.json !== undefined) headers['Content-Type'] = 'application/json';
  const timeout = AbortSignal.timeout(options.timeout ?? 15_000);
  const signal = options.signal ? AbortSignal.any([options.signal, timeout]) : timeout;
  const response = await send(url(server.base, path), {
    method,
    headers,
    body: body.length ? (body as BodyInit) : undefined,
    cache: 'no-store',
    signal,
  });
  if (!response.ok) throw await failure(response);
  return response;
}

/** A signed request's JSON answer (`undefined` for 204). */
export async function call<T>(server: Server, method: string, path: string, options?: CallOptions): Promise<T> {
  const response = await signedFetch(server, method, path, options);
  if (response.status === 204) return undefined as T;
  return (await response.json()) as T;
}

export interface Info {
  key: string;
  name: string;
  version: string;
}

/**
 * `GET /info?probe=<nonce>` at `base`: the server's key, name and version, if its answer is signed
 * `Sign(server key, "flicks-info-v1\0" ‖ lp(nonce) ‖ lp(name))` by the key it names (and by
 * `expected` when given). A proxy in front can relay but not forge it.
 */
export async function probe(base: string, expected?: Uint8Array, timeout = 6000): Promise<Info> {
  const nonce = random(16);
  const response = await send(url(base, `/info?probe=${encode(nonce)}`), { cache: 'no-store', signal: AbortSignal.timeout(timeout) });
  if (!response.ok) throw await failure(response);
  const info = (await response.json()) as Partial<Info & { signature: string }>;
  const key = typeof info.key === 'string' ? decode(info.key, 33) : null;
  const signature = typeof info.signature === 'string' ? decode(info.signature, 64) : null;
  if (!key || !signature || typeof info.name !== 'string') throw new Error("That address doesn't answer like a Flicks server.");
  if (expected && encode(expected) !== info.key) throw new Error('A different Flicks server answered at that address.');
  const message = new Message('flicks-info-v1').field(nonce).field(utf8(info.name)).bytes();
  if (!(await verify(key, message, signature))) throw new Error("The server's identity didn't check out.");
  return { key: encode(key), name: validName(info.name) ? info.name : 'Flicks', version: String(info.version ?? '') };
}

/** A user, device or server name, as flicks_client::pair::valid_name. */
export function validName(name: string): boolean {
  return name.length > 0 && utf8(name).length <= 64 && name.trim() === name && !/\p{Cc}/u.test(name);
}

/** `https://host:port` from a pairing link address (IPv6 stays bracketed). */
export function addrToBase(addr: string): string {
  return `https://${addr}`;
}

/** An origin from what someone typed: `host:port`, `flicks.example.ts.net` or a URL. */
export function normalizeBase(text: string): string | null {
  const trimmed = text.trim().replace(/\/+$/, '');
  if (!trimmed) return null;
  try {
    const parsed = new URL(/^[a-z][a-z0-9+.-]*:\/\//i.test(trimmed) ? trimmed : `https://${trimmed}`);
    if (parsed.protocol !== 'https:' && parsed.protocol !== 'http:') return null;
    return parsed.origin;
  } catch {
    return null;
  }
}
