export type Kind = 'file' | 'dir' | 'symlink' | 'other';
export type BackendKind = 'local' | 'sftp' | 'scp' | 'docker';

export interface Entry {
  name: string;
  kind: Kind;
  target_kind?: Kind;
  size: number;
  mtime?: number;
  mode?: number;
}

export interface BackendInfo {
  kind: BackendKind;
  sep: string;
  home: string;
  label: string;
}

export interface Listing {
  path: string;
  parent: string | null;
  entries: Entry[];
}

export type SshAuth =
  | { method: 'password'; password: string }
  | { method: 'key'; path: string; passphrase?: string }
  | { method: 'agent' };

export interface SshSpec {
  host: string;
  port: number;
  username: string;
  auth: SshAuth;
  accept_host_key?: string;
}

export interface DockerSpec {
  container: string;
  host?: string;
  user?: string;
}

export type ConnSpec = ({ kind: 'ssh' } & SshSpec) | ({ kind: 'docker' } & DockerSpec);

export interface SshProfile {
  id: string;
  name: string;
  kind: 'ssh';
  host: string;
  port: number;
  username: string;
  auth: 'password' | 'key' | 'agent';
  keyPath?: string;
  /** Whether a password / passphrase is stored in the secret storage (set by the host). */
  hasSecret?: boolean;
}

export interface DockerProfile {
  id: string;
  name: string;
  kind: 'docker';
  container: string;
  host?: string;
  user?: string;
}

export type Profile = SshProfile | DockerProfile;

export interface ContainerInfo {
  id: string;
  name: string;
  image: string;
  state: string;
  status: string;
}

export interface SshConfigHost {
  alias: string;
  host: string;
  port: number;
  user?: string | null;
  identity_file?: string | null;
}

export interface Failure {
  path: string;
  error: { code: string; message: string };
}

export interface Summary {
  files_done: number;
  files_skipped: number;
  files_total: number;
  bytes: number;
  failed: Failure[];
  warnings: string[];
  cancelled: boolean;
  elapsed_ms: number;
}

export type TransferEvent =
  | { type: 'scanning'; job: string; files: number; dirs: number; bytes: number }
  | { type: 'started'; job: string; files_total: number; bytes_total: number }
  | {
      type: 'progress';
      job: string;
      bytes_done: number;
      bytes_total: number;
      files_done: number;
      files_total: number;
      speed: number;
      current: string[];
    };

export type ConflictPolicy = 'overwrite' | 'skip' | 'rename';

export interface ConflictInfo {
  name: string;
  src_kind: Kind;
  dst_kind: Kind;
}
