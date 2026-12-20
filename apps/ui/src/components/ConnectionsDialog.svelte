<script lang="ts">
  import Modal from './Modal.svelte';
  import Icon from './Icon.svelte';
  import ConfirmDialog from './ConfirmDialog.svelte';
  import { app, rpc, errMsg, type Pane } from '../lib/state.svelte';
  import { dialogs, toasts } from '../lib/dialogs.svelte';
  import { t } from '../lib/i18n.svelte';
  import type { ContainerInfo, DockerProfile, Profile, SshConfigHost, SshProfile } from '../lib/types';

  let {
    pane,
    start,
    close,
  }: { pane: Pane; start?: 'ssh' | 'docker' | 'import'; close: (v: unknown) => void } = $props();

  type Draft = Profile;

  let selectedId = $state<string | null>(app.profiles.find((p) => app.conns.some((c) => c.profileId === p.id))?.id ?? app.profiles[0]?.id ?? null);
  let draft = $state<Draft | null>(null);
  let isNew = $state(false);
  let secret = $state('');
  let clearSecret = $state(false);
  let remember = $state(true);
  let containers = $state<ContainerInfo[]>([]);
  let containersError = $state('');
  let loadingContainers = $state(false);
  let importHosts = $state<SshConfigHost[] | null>(null);
  let busy = $state(false);

  function blankSsh(): SshProfile {
    return { id: crypto.randomUUID(), name: '', kind: 'ssh', host: '', port: 22, username: '', auth: 'password' };
  }
  function blankDocker(): DockerProfile {
    return { id: crypto.randomUUID(), name: '', kind: 'docker', container: '' };
  }

  function edit(p: Profile | null) {
    importHosts = null;
    secret = '';
    clearSecret = false;
    remember = true;
    if (!p) {
      draft = null;
      selectedId = null;
      return;
    }
    selectedId = p.id;
    isNew = false;
    draft = structuredClone($state.snapshot(p)) as Draft;
    if (draft.kind === 'docker') void loadContainers();
  }

  function create(kind: 'ssh' | 'docker') {
    importHosts = null;
    selectedId = null;
    isNew = true;
    secret = '';
    clearSecret = false;
    remember = true;
    draft = kind === 'ssh' ? blankSsh() : blankDocker();
    if (kind === 'docker') void loadContainers();
  }

  const initial = (() => start)();
  if (initial === 'import') void openImport();
  else if (initial) create(initial);
  else edit(app.profiles.find((p) => p.id === selectedId) ?? null);

  async function loadContainers() {
    loadingContainers = true;
    containersError = '';
    try {
      const host = draft?.kind === 'docker' ? draft.host : undefined;
      containers = await rpc.call<ContainerInfo[]>('docker.containers', host ? { host } : {});
    } catch (e) {
      containers = [];
      containersError = errMsg(e);
    } finally {
      loadingContainers = false;
    }
  }

  async function openImport() {
    try {
      importHosts = await rpc.call<SshConfigHost[]>('ssh.config_hosts');
      draft = null;
      selectedId = null;
    } catch (e) {
      toasts.show(errMsg(e), 'error');
    }
  }

  function fromConfig(h: SshConfigHost) {
    const p = blankSsh();
    p.name = h.alias;
    p.host = h.host;
    p.port = h.port;
    p.username = h.user ?? '';
    if (h.identity_file) {
      p.auth = 'key';
      p.keyPath = h.identity_file;
    }
    importHosts = null;
    isNew = true;
    draft = p;
  }

  async function browseKey() {
    if (draft?.kind !== 'ssh') return;
    try {
      const f = await rpc.call<string | null>('host.pickFile', { title: t('profile.pickKey') });
      if (f) draft.keyPath = f;
    } catch (e) {
      toasts.show(errMsg(e), 'error');
    }
  }

  const complete = $derived.by(() => {
    const d = draft;
    if (!d) return false;
    if (d.kind === 'docker') return d.container.trim().length > 0;
    return d.host.trim().length > 0 && d.username.trim().length > 0 && d.port > 0 && d.port < 65536 && (d.auth !== 'key' || !!d.keyPath?.trim());
  });

  async function save(): Promise<Profile | null> {
    if (!draft || !complete) return null;
    const p = $state.snapshot(draft) as Profile;
    if (!p.name.trim()) p.name = p.kind === 'ssh' ? `${p.username}@${p.host}` : p.container;
    p.name = p.name.trim();
    const payload: Record<string, unknown> = { profile: p };
    if (p.kind === 'ssh' && p.auth !== 'agent') {
      if (clearSecret) payload.secret = null;
      else if (secret && remember) payload.secret = secret;
    }
    try {
      await rpc.call('host.profiles.save', payload);
      await app.refreshProfiles();
      const saved = app.profiles.find((x) => x.id === p.id) ?? p;
      isNew = false;
      selectedId = p.id;
      draft = structuredClone($state.snapshot(saved)) as Draft;
      // a one-off password that should not be remembered is handed to the connect flow below
      return saved;
    } catch (e) {
      toasts.show(errMsg(e), 'error');
      return null;
    }
  }

  async function saveOnly() {
    busy = true;
    const p = await save();
    busy = false;
    if (p) toasts.show(t('profile.saved'), 'success', 1500);
  }

  async function saveAndConnect() {
    busy = true;
    const oneOff = !remember && secret;
    const p = await save();
    if (!p) {
      busy = false;
      return;
    }
    // an existing live connection for an edited profile must be replaced
    const stale = app.conns.find((c) => c.profileId === p.id);
    if (stale) await app.disconnect(stale);
    const ok = await app.connectProfile(p, pane, oneOff ? secret : undefined);
    busy = false;
    if (ok) close(true);
  }

  async function remove() {
    if (!draft || isNew) return;
    const name = draft.name;
    const ok = await dialogs.open<boolean>(ConfirmDialog, {
      title: t('profile.delete'),
      message: t('profile.deleteConfirm', { name }),
      okText: t('op.delete'),
      danger: true,
    });
    if (!ok) return;
    const id = draft.id;
    try {
      await rpc.call('host.profiles.delete', { id });
      await app.refreshProfiles();
      edit(app.profiles[0] ?? null);
    } catch (e) {
      toasts.show(errMsg(e), 'error');
    }
  }

  const liveIds = $derived(new Set(app.conns.map((c) => c.profileId)));
</script>

<Modal title={t('conn.manageTitle')} onclose={() => close(false)} width={760}>
  <div class="layout">
    <aside>
      <div class="newbtns">
        <button onclick={() => create('ssh')} data-testid="new-ssh"><Icon name="server" size={14} /> SSH</button>
        <button onclick={() => create('docker')} data-testid="new-docker"><Icon name="box" size={14} /> Docker</button>
      </div>
      <button class="import" onclick={openImport}>{t('profile.import')}</button>
      <ul>
        {#each app.profiles as p (p.id)}
          <li>
            <button class="item" class:sel={selectedId === p.id} onclick={() => edit(p)} ondblclick={saveAndConnect}>
              <Icon name={p.kind === 'docker' ? 'box' : 'server'} size={14} />
              <span class="ellipsis">{p.name}</span>
              {#if liveIds.has(p.id)}<span class="live" title={t('conn.connected')}></span>{/if}
            </button>
          </li>
        {/each}
        {#if !app.profiles.length && !draft}<li class="muted none">{t('profile.none')}</li>{/if}
      </ul>
    </aside>

    <div class="form">
      {#if importHosts}
        <h4>{t('profile.importTitle')}</h4>
        {#if !importHosts.length}<p class="muted">{t('profile.importNone')}</p>{/if}
        <ul class="hosts">
          {#each importHosts as h (h.alias)}
            <li>
              <button class="item" onclick={() => fromConfig(h)}>
                <strong>{h.alias}</strong>
                <span class="muted ellipsis">{h.user ? h.user + '@' : ''}{h.host}{h.port !== 22 ? ':' + h.port : ''}</span>
              </button>
            </li>
          {/each}
        </ul>
      {:else if draft}
        <form onsubmit={(e) => (e.preventDefault(), saveAndConnect())} autocomplete="off">
          <label class="field">
            <span>{t('profile.name')}</span>
            <input type="text" bind:value={draft.name} placeholder={draft.kind === 'ssh' ? 'user@host' : 'container'} data-testid="f-name" />
          </label>

          {#if draft.kind === 'ssh'}
            <div class="row2">
              <label class="field grow">
                <span>{t('profile.host')}</span>
                <input type="text" bind:value={draft.host} data-testid="f-host" />
              </label>
              <label class="field port">
                <span>{t('profile.port')}</span>
                <input type="number" bind:value={draft.port} min="1" max="65535" data-testid="f-port" />
              </label>
            </div>
            <label class="field">
              <span>{t('profile.username')}</span>
              <input type="text" bind:value={draft.username} data-testid="f-user" />
            </label>
            <label class="field">
              <span>{t('profile.auth')}</span>
              <select bind:value={draft.auth} data-testid="f-auth">
                <option value="password">{t('profile.authPassword')}</option>
                <option value="key">{t('profile.authKey')}</option>
                <option value="agent">{t('profile.authAgent')}</option>
              </select>
            </label>
            {#if draft.auth === 'key'}
              <label class="field">
                <span>{t('profile.keyFile')}</span>
                <div class="inline">
                  <input type="text" class="grow" bind:value={draft.keyPath} data-testid="f-key" />
                  <button type="button" onclick={browseKey}>{t('profile.browse')}</button>
                </div>
              </label>
            {/if}
            {#if draft.auth !== 'agent'}
              <label class="field">
                <span>{draft.auth === 'key' ? t('prompt.passphrase') : t('prompt.password')}</span>
                <input
                  type="password"
                  bind:value={secret}
                  autocomplete="new-password"
                  placeholder={draft.hasSecret && !clearSecret ? t('profile.secretSaved') : ''}
                  data-testid="f-secret"
                />
              </label>
              <div class="inline checks">
                <label><input type="checkbox" bind:checked={remember} /> {t('profile.remember')}</label>
                {#if draft.hasSecret}
                  <label><input type="checkbox" bind:checked={clearSecret} /> {t('profile.forget')}</label>
                {/if}
              </div>
            {:else}
              <p class="muted">{t('profile.agentHint')}</p>
            {/if}
          {:else}
            <label class="field">
              <span>{t('profile.container')}</span>
              <div class="inline">
                <input type="text" class="grow" list="containers" bind:value={draft.container} data-testid="f-container" />
                <button type="button" class="icon" title={t('op.refresh')} onclick={loadContainers} disabled={loadingContainers}><Icon name="refresh" /></button>
              </div>
              <datalist id="containers">
                {#each containers as c (c.id)}
                  <option value={c.name}>{c.image} - {c.status}</option>
                {/each}
              </datalist>
            </label>
            {#if containersError}
              <p class="err">{containersError}</p>
            {:else if containers.length}
              <div class="chips">
                {#each containers as c (c.id)}
                  <button type="button" class="chip" class:run={c.state === 'running'} onclick={() => draft?.kind === 'docker' && ((draft.container = c.name), !draft.name && (draft.name = c.name))} title="{c.image} - {c.status}">
                    {c.name}
                  </button>
                {/each}
              </div>
            {/if}
            <label class="field">
              <span>{t('profile.dockerUser')}</span>
              <input type="text" bind:value={draft.user} placeholder="root" />
            </label>
            <label class="field">
              <span>{t('profile.dockerHost')}</span>
              <input type="text" bind:value={draft.host} placeholder="unix:///var/run/docker.sock" onchange={loadContainers} />
            </label>
          {/if}
          <button type="submit" hidden aria-label="submit"></button>
        </form>
      {:else}
        <p class="muted">{t('profile.pick')}</p>
      {/if}
    </div>
  </div>

  {#snippet footer()}
    {#if draft && !isNew}<button class="danger" onclick={remove} disabled={busy}>{t('op.delete')}</button>{/if}
    <span class="spacer"></span>
    <button onclick={() => close(false)}>{t('common.close')}</button>
    <button onclick={saveOnly} disabled={!draft || !complete || busy} data-testid="save">{t('common.save')}</button>
    <button class="primary" onclick={saveAndConnect} disabled={!draft || !complete || busy} data-testid="connect">{t('common.connect')}</button>
  {/snippet}
</Modal>

<style>
  .layout {
    display: grid;
    grid-template-columns: 200px 1fr;
    gap: 14px;
    min-height: 330px;
  }
  @media (max-width: 560px) {
    .layout {
      grid-template-columns: 1fr;
    }
  }
  aside {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }
  .newbtns {
    display: flex;
    gap: 6px;
  }
  .newbtns button {
    flex: 1;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 4px;
  }
  .import {
    text-align: left;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    overflow: auto;
    max-height: 300px;
  }
  .item {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    text-align: left;
    background: transparent;
    color: var(--fg);
    padding: 4px 6px;
    border-radius: 0;
  }
  .item:hover {
    background: var(--hover);
  }
  .item.sel {
    background: var(--sel);
    color: var(--sel-fg);
  }
  .live {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--ok);
    margin-left: auto;
    flex: none;
  }
  .none {
    padding: 6px;
  }
  .form {
    min-width: 0;
  }
  h4 {
    margin: 0 0 8px;
  }
  .row2,
  .inline {
    display: flex;
    gap: 8px;
    align-items: center;
  }
  .row2 .field {
    margin-bottom: 8px;
  }
  .grow {
    flex: 1;
  }
  .port {
    width: 90px;
  }
  .checks {
    gap: 16px;
    margin-bottom: 8px;
  }
  .checks label {
    display: inline-flex;
    gap: 5px;
    align-items: center;
  }
  .spacer {
    flex: 1;
  }
  .err {
    color: var(--danger);
    margin: 0 0 8px;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    margin: -2px 0 8px;
  }
  .chip {
    padding: 1px 8px;
    border-radius: 10px;
    font-size: 0.92em;
    opacity: 0.7;
  }
  .chip.run {
    opacity: 1;
    border-color: var(--ok);
  }
  .hosts .item {
    flex-direction: column;
    align-items: flex-start;
    gap: 0;
  }
</style>

