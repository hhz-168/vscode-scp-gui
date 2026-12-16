import { spawn, type ChildProcessWithoutNullStreams } from 'node:child_process';
import { createInterface } from 'node:readline';

export type Message = Record<string, any>;

/** The Rust engine, spoken to with newline-delimited JSON over stdio. */
export class Sidecar {
  private proc: ChildProcessWithoutNullStreams;
  private closed = false;

  constructor(
    binary: string,
    private onMessage: (msg: Message) => void,
    private onExit: (message: string) => void,
    env: NodeJS.ProcessEnv = {},
  ) {
    this.proc = spawn(binary, [], { stdio: 'pipe', windowsHide: true, env: { ...process.env, ...env } });
    const stderr: string[] = [];
    this.proc.stderr.on('data', (d: Buffer) => {
      stderr.push(d.toString());
      if (stderr.length > 50) stderr.shift();
    });
    createInterface({ input: this.proc.stdout }).on('line', (line) => {
      if (!line.trim()) return;
      try {
        this.onMessage(JSON.parse(line));
      } catch {
        /* ignore garbage */
      }
    });
    this.proc.on('error', (e) => this.finish(`Cannot start the transfer engine (${binary}): ${e.message}`));
    this.proc.on('exit', (code, signal) =>
      this.finish(`The transfer engine exited (${signal ?? code}).${stderr.length ? '\n' + stderr.join('').slice(-800) : ''}`),
    );
    this.proc.stdin.on('error', () => {
      /* the exit handler reports it */
    });
  }

  private finish(message: string) {
    if (this.closed) return;
    this.closed = true;
    this.onExit(message);
  }

  send(msg: Message) {
    if (this.closed) return false;
    return this.proc.stdin.write(JSON.stringify(msg) + '\n');
  }

  dispose() {
    if (this.closed) return;
    this.closed = true;
    try {
      this.proc.stdin.end();
    } catch {
      /* ignore */
    }
    // the engine exits on stdin EOF; make sure it really goes away
    const t = setTimeout(() => this.proc.kill(), 2000);
    this.proc.on('exit', () => clearTimeout(t));
  }
}
