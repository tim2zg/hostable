<script lang="ts">
  import { toasts } from './toast';
</script>

<div class="notifications" aria-live="polite" aria-relevant="additions">
  {#each $toasts as t (t.id)}
    <div class="toast" data-kind={t.type}>
      <span class="message">{t.message}</span>
      <button aria-label="Dismiss notification" on:click={() => toasts.remove(t.id)}>
        <svg viewBox="0 0 20 20" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.6" aria-hidden="true">
          <path d="M5 5L15 15M5 15L15 5"/>
        </svg>
      </button>
    </div>
  {/each}
</div>

<style>
  .notifications {
    position: fixed;
    bottom: 18px;
    right: 18px;
    display: grid;
    gap: 8px;
    z-index: 9999;
    pointer-events: none;
    width: min(360px, calc(100vw - 36px));
  }
  .toast {
    pointer-events: auto;
    background: var(--raised);
    color: var(--text);
    border: 1px solid var(--line);
    border-radius: 10px;
    padding: 10px 10px 10px 14px;
    display: flex;
    align-items: center;
    gap: 12px;
    box-shadow: 0 6px 24px rgb(0 0 0 / 24%);
  }
  .toast::before {
    content: '';
    width: 8px;
    height: 8px;
    flex-shrink: 0;
    background: var(--muted);
    border-radius: 50%;
  }
  [data-kind="success"]::before { background: var(--accent); }
  [data-kind="error"]::before { background: var(--danger); }
  [data-kind="warn"]::before { background: var(--warn); }
  .message { flex-grow: 1; overflow-wrap: anywhere; }
  button {
    background: transparent;
    border: 0;
    color: var(--muted);
    min-height: 0;
    padding: 5px;
    display: inline-flex;
  }
  button:hover { color: var(--text); }
</style>
