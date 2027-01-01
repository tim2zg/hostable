import { writable } from 'svelte/store';
import { apiGet } from './api';

export type NodeStats = {
  node: string; status: string; uptime: number | null;
  cpu: number | null; maxcpu: number | null; mem: number | null; maxmem: number | null;
  disk: number | null; maxdisk: number | null;
};
export type Guest = NodeStats & {
  vmid: number; name: string; type: 'qemu' | 'lxc'; template: boolean; tags: string | null; canPower?: boolean;
  netin?: number | null; netout?: number | null; diskread?: number | null; diskwrite?: number | null;
};
type Access = { readOnly?: boolean; defaultNode?: string };
type Snapshot = Access & {
  cpu: number | null; ram: number | null; disk: number | null;
  activeLxcs: number; activeVms: number; nodes: NodeStats[]; guests: Guest[];
  storage?: {node: string; name: string; type: string | null; status: string;
    used: number | null; total: number | null; shared: boolean}[];
};

export const stats = writable<Snapshot | null>(null);
export const statsError = writable('');
export const lastUpdate = writable(0);
export const readOnly = writable(true);
export const defaultNode = writable('');
export const refreshing = writable(false);

export function setAccess(info: Access) {
  readOnly.set(info.readOnly === true);
  defaultNode.set(info.defaultNode || '');
}

let request: Promise<void> | null = null;
let controller: AbortController | undefined;

export function clearSession() {
  controller?.abort();
  controller = undefined;
  request = null;
  stats.set(null);
  statsError.set('');
  lastUpdate.set(0);
  refreshing.set(false);
  setAccess({ readOnly: true });
}

// One request shared by the overview, guest list, quick search and manual refresh.
export function refreshStats(): Promise<void> {
  if (request) return request;
  const current = controller = new AbortController();
  refreshing.set(true);
  const timeout = window.setTimeout(() => current.abort(), 12000);
  request = apiGet('/stats', current.signal).then((snapshot: Snapshot) => {
    if (current !== controller || current.signal.aborted) return;
    if (!snapshot || typeof snapshot !== 'object') throw new Error('Invalid node data');
    if (typeof snapshot.readOnly === 'boolean') setAccess(snapshot);
    stats.set({ ...snapshot, nodes: snapshot.nodes ?? [], guests: snapshot.guests ?? [] });
    lastUpdate.set(Date.now());
    statsError.set('');
  }).catch(() => {
    if (current === controller) statsError.set('Unable to refresh Proxmox data. Check the node connection and audit permissions.');
  }).finally(() => {
    clearTimeout(timeout);
    if (current === controller) {
      request = null;
      refreshing.set(false);
    }
  });
  return request;
}
