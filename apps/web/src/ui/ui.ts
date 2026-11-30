import { createStore } from '../lib/store';

export type Modal = { kind: 'connect' } | { kind: 'fix'; media: string; title?: string } | null;

export const ui = createStore<{ modal: Modal; playing: string | null; search: string; toasts: { id: number; text: string; bad?: boolean }[] }>({
  modal: null,
  playing: null,
  search: '',
  toasts: [],
});

let next = 1;
export function toast(text: string, bad = false) {
  const id = next++;
  ui.set((s) => ({ ...s, toasts: [...s.toasts, { id, text, bad }] }));
  setTimeout(() => ui.set((s) => ({ ...s, toasts: s.toasts.filter((t) => t.id !== id) })), 4200);
}

export const openModal = (modal: Modal) => ui.set((s) => ({ ...s, modal }));
export const play = (titleKey: string) => ui.set((s) => ({ ...s, playing: titleKey }));
