// This browser's device key and saved state, in IndexedDB. The key is a non-extractable WebCrypto
// P-256 pair: it can sign but never be read. Same database and key entry as the earlier Rune web
// app, so a browser that paired before keeps its identity.

import { compress } from './p256';

const STORE = 'flicks';
let opened: Promise<IDBDatabase> | undefined;

function db(): Promise<IDBDatabase> {
  opened ??= new Promise<IDBDatabase>((resolve, reject) => {
    const open = indexedDB.open('flicks', 1);
    open.onupgradeneeded = () => open.result.createObjectStore(STORE);
    open.onsuccess = () => resolve(open.result);
    open.onerror = () => reject(open.error);
  }).catch((error) => {
    opened = undefined;
    throw error;
  });
  return opened;
}

async function access<T>(mode: IDBTransactionMode, use: (store: IDBObjectStore) => IDBRequest): Promise<T> {
  const store = (await db()).transaction(STORE, mode).objectStore(STORE);
  return new Promise<T>((resolve, reject) => {
    const request = use(store);
    request.onsuccess = () => resolve(request.result as T);
    request.onerror = () => reject(request.error);
  });
}

export const load = <T>(name: string) => access<T | undefined>('readonly', (s) => s.get(name));
export const save = (name: string, value: unknown) => access<unknown>('readwrite', (s) => s.put(value, name)).then(() => {});
export const remove = (name: string) => access<unknown>('readwrite', (s) => s.delete(name)).then(() => {});

let pair: Promise<CryptoKeyPair> | undefined;

function keyPair(): Promise<CryptoKeyPair> {
  pair ??= (async () => {
    let saved = await load<CryptoKeyPair>('key');
    if (!saved) {
      saved = await crypto.subtle.generateKey({ name: 'ECDSA', namedCurve: 'P-256' }, false, ['sign']);
      await save('key', saved);
    }
    return saved;
  })().catch((error) => {
    pair = undefined;
    throw error;
  });
  return pair;
}

let publicKey: Promise<Uint8Array> | undefined;

/** This device's public key, SEC1 compressed (33 bytes) as every Flicks message has it. */
export function deviceKey(): Promise<Uint8Array> {
  publicKey ??= keyPair().then(async (k) => compress(new Uint8Array(await crypto.subtle.exportKey('raw', k.publicKey))));
  return publicKey;
}

/** An ECDSA P-256 SHA-256 signature, `r ‖ s` (64 bytes), as flicks_client::keys::sign makes. */
export async function sign(message: Uint8Array): Promise<Uint8Array> {
  const key = await keyPair();
  return new Uint8Array(await crypto.subtle.sign({ name: 'ECDSA', hash: 'SHA-256' }, key.privateKey, message as BufferSource));
}
