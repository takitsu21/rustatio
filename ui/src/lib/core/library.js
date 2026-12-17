import { get, writable } from 'svelte/store';
import { api } from '../api.js';
import { revise } from './workflow.js';

const empty = { items: [], default: null, revision: 0 };
export const library = writable(empty);
export const loadError = writable('');

export async function loadLibrary() {
  await api.getWorkflows().then(
    data => {
      library.set(data ?? empty);
      loadError.set('');
    },
    error => loadError.set(`Could not load workflows: ${error}`)
  );
}

async function persist(next) {
  if (get(loadError)) throw new Error(get(loadError));
  await api.saveWorkflows(next);
  library.set({ ...next, revision: next.revision + 1 });
}

export async function storeWorkflow(original, flow) {
  await persist(revise(get(library), original, flow));
}

export function setDefault(flow, disabled = false) {
  return persist({ ...get(library), default: flow, disabled });
}
