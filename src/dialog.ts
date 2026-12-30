import type { ObjectDirective } from 'vue';

const previous = new WeakMap<HTMLElement, HTMLElement>();
const selector = 'button:enabled, input:enabled, textarea:enabled, select:enabled, summary';

function trapTab(event: KeyboardEvent) {
  if (event.key !== 'Tab') return;
  const root = event.currentTarget as HTMLElement;
  const items = Array.from(root.querySelectorAll<HTMLElement>(selector)).filter(el => el.getClientRects().length);
  const first = items[0], last = items[items.length - 1];
  if (!first) { event.preventDefault(); return; }
  if (event.shiftKey && document.activeElement === first) {
    event.preventDefault();
    last.focus();
  } else if (!event.shiftKey && document.activeElement === last) {
    event.preventDefault();
    first.focus();
  }
}

export const vDialog: ObjectDirective<HTMLElement> = {
  mounted(el) {
    if (document.activeElement instanceof HTMLElement) previous.set(el, document.activeElement);
    el.addEventListener('keydown', trapTab);
    el.querySelector<HTMLElement>('textarea, input')?.focus();
    if (!el.contains(document.activeElement)) el.querySelector<HTMLElement>(selector)?.focus();
  },
  unmounted(el) {
    el.removeEventListener('keydown', trapTab);
    previous.get(el)?.focus({ preventScroll: true });
    previous.delete(el);
  },
};
