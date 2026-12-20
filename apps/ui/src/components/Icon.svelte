<script lang="ts" module>
  export type IconName =
    | 'folder'
    | 'file'
    | 'link'
    | 'up'
    | 'back'
    | 'refresh'
    | 'newfolder'
    | 'trash'
    | 'edit'
    | 'right'
    | 'left'
    | 'eye'
    | 'eyeoff'
    | 'x'
    | 'plug'
    | 'box'
    | 'server'
    | 'computer'
    | 'chevron'
    | 'plus'
    | 'cancel'
    | 'check'
    | 'alert'
    | 'drive'
    | 'home'
    | 'copy'
    | 'lock'
    | 'info'
    | 'gear'
    | 'open'
    | 'swap';
</script>

<script lang="ts">
  let { name, size = 16 }: { name: IconName; size?: number } = $props();

  // 16x16 stroke icons
  const paths: Record<IconName, string> = {
    folder: 'M1.5 3.5h4l1.5 1.5h7.5v8h-13z',
    file: 'M3.5 1.5h6l3 3v10h-9z M9.5 1.5v3h3',
    link: 'M6.5 9.5l3-3 M7 4.5l1-1a2.5 2.5 0 013.5 3.5l-1 1 M9 11.5l-1 1a2.5 2.5 0 01-3.5-3.5l1-1',
    up: 'M8 13V3 M3.5 7.5L8 3l4.5 4.5',
    back: 'M13 8H3 M7.5 3.5L3 8l4.5 4.5',
    refresh: 'M13 8a5 5 0 11-1.6-3.7 M13 2.5v3h-3',
    newfolder: 'M1.5 3.5h4l1.5 1.5h7.5v8h-13z M8 7v4 M6 9h4',
    trash: 'M2.5 4h11 M6 4V2.5h4V4 M4 4l.7 9.5h6.6L12 4 M6.7 6.5v5 M9.3 6.5v5',
    edit: 'M2.5 13.5l.5-3L11 2.5l2.5 2.5L5.5 13z M9.5 4l2.5 2.5',
    right: 'M3 8h10 M8.5 3.5L13 8l-4.5 4.5',
    left: 'M13 8H3 M7.5 3.5L3 8l4.5 4.5',
    eye: 'M1 8s2.5-4.5 7-4.5S15 8 15 8s-2.5 4.5-7 4.5S1 8 1 8z M8 10a2 2 0 100-4 2 2 0 000 4z',
    eyeoff: 'M2 2l12 12 M6.2 4c.6-.2 1.1-.3 1.8-.3 4.5 0 7 4.3 7 4.3s-.8 1.3-2.2 2.5 M4 5.3C2.2 6.6 1 8 1 8s2.5 4.5 7 4.5c1 0 1.9-.2 2.7-.6',
    x: 'M3.5 3.5l9 9 M12.5 3.5l-9 9',
    plug: 'M6 2v4 M10 2v4 M4 6h8v2.5a4 4 0 01-8 0z M8 12.5V15',
    box: 'M2 4.5L8 2l6 2.5v7L8 14l-6-2.5z M2 4.5L8 7l6-2.5 M8 7v7',
    server: 'M2 3h12v4H2z M2 9h12v4H2z M4.5 5h.01 M4.5 11h.01',
    computer: 'M2 3h12v8H2z M5.5 14h5 M8 11v3',
    chevron: 'M4 6l4 4 4-4',
    plus: 'M8 3v10 M3 8h10',
    cancel: 'M8 14.5a6.5 6.5 0 100-13 6.5 6.5 0 000 13z M4 4l8 8',
    check: 'M3 8.5l3.5 3.5L13 4.5',
    alert: 'M8 2l6.5 11.5h-13z M8 6.5v3 M8 11.5h.01',
    drive: 'M2 9l2-5h8l2 5v3.5H2z M2 9h12 M11.5 11h.01',
    home: 'M2 7.5L8 2.5l6 5 M3.5 6.5v7h3.5v-4h2v4h3.5v-7',
    copy: 'M5.5 5.5h8v8h-8z M10.5 5.5v-3h-8v8h3',
    lock: 'M3.5 7.5h9v6h-9z M5.5 7.5V5a2.5 2.5 0 015 0v2.5',
    info: 'M8 14.5a6.5 6.5 0 100-13 6.5 6.5 0 000 13z M8 7v4.5 M8 4.75h.01',
    gear: 'M8 10a2 2 0 100-4 2 2 0 000 4z M8 1.5v2 M8 12.5v2 M1.5 8h2 M12.5 8h2 M3.4 3.4l1.4 1.4 M11.2 11.2l1.4 1.4 M3.4 12.6l1.4-1.4 M11.2 4.8l1.4-1.4',
    open: 'M1.5 3.5h4l1.5 1.5h7v2 M1.5 3.5v9.5h11l2-6h-11l-2 6',
    swap: 'M2 5.5h11 M10 2.5l3 3-3 3 M14 10.5H3 M6 7.5l-3 3 3 3',
  };
</script>

<svg
  width={size}
  height={size}
  viewBox="0 0 16 16"
  fill="none"
  stroke="currentColor"
  stroke-width="1.3"
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
>
  <path d={paths[name]} />
</svg>

