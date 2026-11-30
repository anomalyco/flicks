// The device's side of pairing (crates/client/src/pair.rs). The link carries the server key, a
// 128-bit one-time code and `host:port` addresses; the device proves it knows the code:
//
//   transcript = "flicks-pair-v1\0" ‖ lp(server key) ‖ lp(device key) ‖ lp(device name)
//   proof      = HMAC-SHA256(HKDF-SHA256(salt = "flicks pair v1" ‖ server key, ikm = code), transcript)
//   signature  = Sign(device key, "flicks-pair-req-v1\0" ‖ lp(transcript) ‖ proof)
//   reply      = Sign(server key, "flicks-pair-ok-v1\0" ‖ lp(transcript) ‖ lp(user) ‖ admin (1 byte))

import { Message, concat, decode, encode, utf8 } from './bytes';
import { deviceKey, sign } from './device';
import { addrToBase, normalizeBase, probe, send, validName } from './net';
import { decompress, verify } from './p256';
import type { Server } from './types';

export interface Link {
  key: Uint8Array;
  code: Uint8Array;
  addrs: string[];
}

/** A link address: `host:port`, IPv6 bracketed, as flicks_client::pair::valid_addr. */
function validAddr(addr: string): boolean {
  const at = addr.lastIndexOf(':');
  if (at <= 0 || addr.length > 256) return false;
  const host = addr.slice(0, at);
  const port = Number(addr.slice(at + 1));
  if (!/^\d+$/.test(addr.slice(at + 1)) || port > 65535) return false;
  if (host.includes(':') && !/^\[[0-9a-fA-F:.]+\]$/.test(host)) return false;
  return !/[\s&=#/?']/.test(addr) && !/\p{Cc}/u.test(addr);
}

/** `flicks://pair?key=<server key>&code=<code>&addr=<host:port>…`, or `null`. */
export function parseLink(text: string): Link | null {
  const query = text.trim().match(/^flicks:\/\/pair\?(.*)$/)?.[1];
  if (query === undefined) return null;
  let key: Uint8Array | null = null;
  let code: Uint8Array | null = null;
  const addrs: string[] = [];
  for (const pair of query.split('&').slice(0, 64)) {
    const at = pair.indexOf('=');
    if (at < 0) return null;
    const [name, value] = [pair.slice(0, at), pair.slice(at + 1)];
    if (name === 'key') key = decode(value, 33);
    else if (name === 'code') code = decode(value, 16);
    else if (name === 'addr') {
      if (!validAddr(value)) return null;
      addrs.push(value);
    }
  }
  if (!key || key.length !== 33 || !decompress(key) || !code || code.length !== 16 || addrs.length === 0) return null;
  return { key, code, addrs };
}

async function proof(serverKey: Uint8Array, code: Uint8Array, transcript: Uint8Array): Promise<Uint8Array> {
  const ikm = await crypto.subtle.importKey('raw', code as BufferSource, 'HKDF', false, ['deriveBits']);
  const salt = concat(utf8('flicks pair v1'), serverKey);
  const bits = await crypto.subtle.deriveBits(
    { name: 'HKDF', hash: 'SHA-256', salt: salt as BufferSource, info: new Uint8Array() },
    ikm,
    256,
  );
  const mac = await crypto.subtle.importKey('raw', bits, { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']);
  return new Uint8Array(await crypto.subtle.sign('HMAC', mac, transcript as BufferSource));
}

/**
 * Where to reach the link's server from this browser, in order: the address typed in, this page's
 * own origin (when a Flicks server served it), then each link address over HTTPS. The first whose
 * `/info` answer is signed by the link's key wins.
 */
async function reach(link: Link, typed: string | null): Promise<{ base: string; name: string }> {
  const candidates = [...new Set([typed, location.origin, ...link.addrs.map(addrToBase)].filter((b): b is string => !!b))];
  const errors: string[] = [];
  for (const base of candidates) {
    try {
      const info = await probe(base, link.key, 5000);
      return { base, name: info.name };
    } catch (error) {
      if (base === typed) errors.push(`${base}: ${(error as Error).message}`);
    }
  }
  throw new Error(
    errors[0] ??
      "Couldn't reach that server from this browser. Enter the HTTPS address it's reachable at (a tailnet name, tunnel or reverse proxy).",
  );
}

/** Pairs with the link's server and returns it, ready to save. */
export async function pairServer(text: string, typedBase: string, deviceName: string): Promise<Server> {
  const link = parseLink(text);
  if (!link) throw new Error("That isn't a Flicks pairing link (it starts with flicks://pair?).");
  const typed = typedBase.trim() ? normalizeBase(typedBase) : null;
  if (typedBase.trim() && !typed) throw new Error("That address isn't a URL or host:port.");
  if (!validName(deviceName)) throw new Error('Name this browser in 1–64 characters.');
  const { base, name } = await reach(link, typed);
  const device = await deviceKey();
  const transcript = new Message('flicks-pair-v1').field(link.key).field(device).field(utf8(deviceName)).bytes();
  const mac = await proof(link.key, link.code, transcript);
  const signature = await sign(new Message('flicks-pair-req-v1').field(transcript).fixed(mac).bytes());
  // pair::Request: every binary field base64url.
  const body = JSON.stringify({ key: encode(device), name: deviceName, proof: encode(mac), signature: encode(signature) });
  const response = await send(base === location.origin ? '/pair/redeem' : base + '/pair/redeem', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body,
    cache: 'no-store',
    signal: AbortSignal.timeout(15_000),
  });
  if (!response.ok) {
    let message = '';
    try {
      message = ((await response.json()) as { error?: string }).error ?? '';
    } catch {
      // No JSON body.
    }
    throw new Error(
      message ||
        ({ 401: 'That link has expired or was already used. Make a new one on the server.', 403: "The link's code didn't check out." } as Record<number, string>)[
          response.status
        ] ||
        `The server answered ${response.status}.`,
    );
  }
  const reply = (await response.json()) as { user?: unknown; admin?: unknown; signature?: unknown };
  if (typeof reply.user !== 'string' || typeof reply.admin !== 'boolean' || typeof reply.signature !== 'string') {
    throw new Error("The server's answer is malformed.");
  }
  const ok = new Message('flicks-pair-ok-v1')
    .field(transcript)
    .field(utf8(reply.user))
    .fixed(new Uint8Array([reply.admin ? 1 : 0]))
    .bytes();
  const replySignature = decode(reply.signature, 64);
  if (!replySignature || !(await verify(link.key, ok, replySignature))) {
    throw new Error("The server's answer wasn't signed by the server the link names.");
  }
  return { key: encode(link.key), name, addrs: link.addrs, base, user: reply.user, admin: reply.admin };
}
