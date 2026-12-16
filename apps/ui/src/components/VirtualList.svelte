<script lang="ts" generics="T">
  import type { Snippet } from 'svelte';

  let {
    items,
    rowHeight = 24,
    overscan = 6,
    key,
    row,
    class: cls = '',
  }: {
    items: T[];
    rowHeight?: number;
    overscan?: number;
    key: (item: T) => string;
    row: Snippet<[T, number]>;
    class?: string;
  } = $props();

  let el: HTMLDivElement;
  let scrollTop = $state(0);
  let height = $state(300);

  const start = $derived(Math.max(0, Math.floor(scrollTop / rowHeight) - overscan));
  const end = $derived(Math.min(items.length, Math.ceil((scrollTop + height) / rowHeight) + overscan));
  const slice = $derived(items.slice(start, end));

  export function scrollToIndex(i: number) {
    if (!el) return;
    const top = i * rowHeight;
    if (top < el.scrollTop) el.scrollTop = top;
    else if (top + rowHeight > el.scrollTop + el.clientHeight) el.scrollTop = top + rowHeight - el.clientHeight;
  }
</script>

<div class="vl {cls}" bind:this={el} bind:clientHeight={height} onscroll={() => (scrollTop = el.scrollTop)} role="presentation">
  <div style:height="{items.length * rowHeight}px" class="space">
    <div style:transform="translateY({start * rowHeight}px)">
      {#each slice as item, i (key(item))}
        {@render row(item, start + i)}
      {/each}
    </div>
  </div>
</div>

<style>
  .vl {
    overflow: auto;
    flex: 1;
    min-height: 0;
    position: relative;
  }
  .space {
    position: relative;
  }
</style>
