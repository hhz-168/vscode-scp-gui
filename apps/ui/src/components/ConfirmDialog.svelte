<script lang="ts">
  import Modal from './Modal.svelte';
  import { t } from '../lib/i18n.svelte';

  let {
    title,
    message,
    okText,
    danger = false,
    hideCancel = false,
    mono = false,
    close,
  }: {
    title: string;
    message: string;
    okText?: string;
    danger?: boolean;
    hideCancel?: boolean;
    mono?: boolean;
    close: (v: boolean) => void;
  } = $props();
</script>

<Modal {title} onclose={() => close(false)} width={mono ? 520 : 440}>
  <div class="msg" class:mono>{message}</div>
  {#snippet footer()}
    {#if !hideCancel}<button onclick={() => close(false)}>{t('common.cancel')}</button>{/if}
    <button class={danger ? 'danger' : 'primary'} onclick={() => close(true)}>{okText ?? t('common.ok')}</button>
  {/snippet}
</Modal>

<style>
  .msg {
    white-space: pre-wrap;
    word-break: break-word;
    user-select: text;
    line-height: 1.5;
  }
</style>
