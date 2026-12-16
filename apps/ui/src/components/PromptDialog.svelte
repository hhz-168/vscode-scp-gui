<script lang="ts">
  import Modal from './Modal.svelte';
  import { t } from '../lib/i18n.svelte';
  import { validName } from '../lib/util';

  let {
    title,
    label,
    value = '',
    hint,
    password = false,
    okText,
    validateName = false,
    allowEmpty = false,
    close,
  }: {
    title: string;
    label: string;
    value?: string;
    hint?: string;
    password?: boolean;
    okText?: string;
    validateName?: boolean;
    allowEmpty?: boolean;
    close: (v: string | null) => void;
  } = $props();

  // svelte-ignore state_referenced_locally
  let text = $state(value);
  const invalid = $derived(validateName ? !validName(text) : !allowEmpty && text.length === 0);

  function submit() {
    if (!invalid) close(text);
  }
</script>

<Modal {title} onclose={() => close(null)}>
  <form onsubmit={(e) => (e.preventDefault(), submit())}>
    {#if hint}<p class="hint">{hint}</p>{/if}
    <label class="field">
      <span>{label}</span>
      {#if password}
        <input type="password" bind:value={text} autocomplete="off" />
      {:else}
        <input type="text" bind:value={text} />
      {/if}
    </label>
    {#if validateName && text && invalid}<p class="err">{t('prompt.invalidName')}</p>{/if}
    <button type="submit" hidden aria-label="submit"></button>
  </form>
  {#snippet footer()}
    <button onclick={() => close(null)}>{t('common.cancel')}</button>
    <button class="primary" disabled={invalid} onclick={submit}>{okText ?? t('common.ok')}</button>
  {/snippet}
</Modal>

<style>
  .hint {
    margin: 0 0 10px;
    color: var(--warn);
    white-space: pre-wrap;
    user-select: text;
  }
  .err {
    margin: 0;
    color: var(--danger);
  }
</style>

