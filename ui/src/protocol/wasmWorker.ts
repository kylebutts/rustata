/**
 * Browser WebAssembly transport (`kind: "wasm"`, `channel: "worker"`).
 *
 * Hosts `crates/rustata-wasm` inside a dedicated module Web Worker so the main UI thread never
 * blocks during estimation or Mata loops, and requires zero COOP/COEP SharedArrayBuffer headers.
 *
 * Cancellation (`cancel()`):
 * - When idle: returns `{ requested: false, request_id: null }`.
 * - While a command is executing synchronously inside WASM: terminates the busy worker
 *   immediately, settles the in-flight execution request as cancelled (`rc: 1`,
 *   `cancelled: true`) alongside a matching `cancelled` session event, spawns a fresh worker,
 *   restores the cached virtual workspace files, and notifies `onSessionChange`.
 *
 * When the engine crashes, mostly because it reaches the 4 GB that WebAssembly can address, the page
 * starts a new one in the same way, and the failed call says what happened and what is back.
 *
 * To make both possible the page keeps a copy of the session, renewed after every command that
 * can change it. The datasets in it are named byte arrays: the engine sends one only when the page
 * does not have it, so a command that leaves the data alone costs the same for any amount of data.
 * It keeps the compiled engine too: the next worker starts from it and downloads only its scripts.
 */

import { emitWorkbenchTelemetry } from "../lib/telemetry";
import { PROTOCOL_VERSION } from "./constants";
import {
  EventHub,
  SessionHub,
  StatusHub,
  TransportError,
  buildRequest,
  createIdPrefix,
  parseEvent,
  parseResponse,
  unwrapResponse,
  type ConnectionStatus,
  type ProtocolTransport,
  type RequestOptions,
  type Unsubscribe,
  type WorkspaceFileSummary,
  type WorkspaceUploadFile,
} from "./transport";
import type { CancelResult, ExecResult, RpcId, SessionEvent, SessionInfo } from "./types";
import type {
  RestoredCheckpointSummary,
  SessionPart,
  SessionSnapshot,
  WorkerInboundMessage,
  WorkerOutboundMessage,
} from "./wasm.worker";

export interface WorkerLike {
  postMessage(message: WorkerInboundMessage, transfer?: Transferable[]): void;
  terminate(): void;
  onmessage: ((event: MessageEvent<WorkerOutboundMessage>) => void) | null;
  onerror: ((event: ErrorEvent) => void) | null;
}

export interface WasmWorkerTransportOptions {
  /** Base URL where `rustata_wasm.js` and `rustata_wasm_bg.wasm` are served. Defaults to `./wasm/`. */
  wasmBaseUrl?: string;
  /** Seed the 3 built-in synthetic econ tutorials on first boot (default `true`). */
  seedTutorials?: boolean;
  /** Custom worker constructor for tests. */
  workerFactory?: () => WorkerLike;
  /** Pauses between the attempts to load the engine; after the last one the user has to ask. */
  retryDelaysMs?: readonly number[];
  fetch?: typeof fetch;
}

/** True when the page explicitly requests the in-browser WASM playground. */
export function isWasmRuntime(scope: Record<string, unknown> = globalThis as Record<string, unknown>): boolean {
  if (scope.__RUSTATA_WASM_MODE__ === true) return true;
  if (import.meta.env?.VITE_RUSTATA_TRANSPORT === "wasm") return true;
  const loc = scope.location as { search?: string } | undefined;
  if (loc && typeof loc.search === "string") {
    const params = new URLSearchParams(loc.search);
    if (params.get("mode") === "wasm") return true;
  }
  return false;
}

function defaultWasmBaseUrl(): string {
  if (typeof window !== "undefined" && window.location) {
    return new URL("wasm/", window.location.href).href;
  }
  return "./wasm/";
}

function defaultWorkerFactory(): WorkerLike {
  return new Worker(new URL("./wasm.worker.ts", import.meta.url), { type: "module" });
}

const SESSION_LOST =
  "The browser engine restarted and could not bring back your data and results. " +
  "Your files are still in the workspace: open your data again and rerun your do-file.";

/** What a new engine has of the session before it. */
interface Recovery {
  restoredSummary: RestoredCheckpointSummary | null;
  /** Commands that finished after the last copy of the session, and are not in it. */
  undone: number;
  /** The copy could not be loaded: only the files are there. */
  lost: boolean;
}

function restartNotice({ undone: runs, lost }: Recovery): string | null {
  if (lost) return SESSION_LOST;
  if (runs === 0) return null;
  return runs === 1
    ? "The browser engine restarted and your last command is undone. Run it again."
    : `The browser engine restarted and your last ${runs} commands are undone. Run them again.`;
}

const CRASH_REASON =
  "With large data, that usually means it ran out of memory (it can use 4 GB at most).";

/** What is back after a crash, during a command or not. */
function crashOutcome(command: boolean, { undone, lost }: Recovery): string {
  const commands = undone + (command ? 1 : 0);
  const one = command ? "the command" : "your last command";
  const since =
    commands === 0
      ? ""
      : ` as they were before ${commands === 1 ? one : `your last ${commands} commands`}`;
  const state = lost
    ? "It could not bring back your data and results. Your files are still in the workspace."
    : `Your data, results and files are back${since}. ` +
      "Programs, Mata, constraints and settings such as the seed are not: run those lines again.";
  return (
    `${state} Try fewer rows or variables, or use the desktop app or the command line, ` +
    "which do not have this limit."
  );
}

const NOT_KEPT =
  "The browser could not back up your session after the last command. " +
  "If you cancel a command now, everything since the last backup is undone. " +
  "Save your data to keep it.";

/** The new engine works, but it could not load the session the page kept. */
class SessionRestoreError extends TransportError {}

/** There is no new engine. */
class EngineStartError extends Error {
  /** `again`: another attempt can go better. */
  constructor(
    message: string,
    readonly again: boolean,
    /** The engine arrived, and broke down or got no memory: a new download changes nothing. */
    readonly crashed = false,
  ) {
    super(message);
  }
}

/** The calls that the results show as a command. */
const COMMANDS = new Set([
  "session.eval",
  "session.run_file",
  "files.open_dta",
  "files.import_data",
  "import_data",
]);

/** What a new engine gets from the page. */
type Restore = "nothing" | "files" | "session";

interface PendingCall {
  kind: "rpc" | "upload" | "download" | "delete" | "list_files" | "snapshot" | "import_data";
  method?: string;
  rpcId?: RpcId;
  startedAt: number;
  resolve: (value: unknown) => void;
  reject: (err: unknown) => void;
}

function isCommand(call: PendingCall | undefined): boolean {
  return call !== undefined && COMMANDS.has(call.method ?? call.kind);
}

function crashedWhile(call: PendingCall | undefined): string {
  if (call?.kind === "snapshot") {
    return "The browser engine stopped after your last command, while the page was copying the session.";
  }
  if (call?.kind === "upload") return "The browser engine stopped while importing a file.";
  return isCommand(call)
    ? "The browser engine stopped while running this command."
    : "The browser engine stopped.";
}

export class WasmWorkerTransport implements ProtocolTransport {
  readonly kind = "wasm" as const;

  private readonly wasmBaseUrl: string;
  private readonly seedTutorials: boolean;
  private readonly workerFactory: () => WorkerLike;
  private readonly retryDelaysMs: readonly number[];
  private readonly fetch: typeof fetch;
  private readonly statusHub = new StatusHub();
  private readonly eventHub = new EventHub();
  private readonly sessionHub = new SessionHub();
  private readonly idPrefix = createIdPrefix();
  private idCounter = 0;
  private callCounter = 0;
  private generation = 0;
  private syntheticEventSeq = 100_000;
  /** The worker whose engine runs; null while one starts. */
  private worker: WorkerLike | null = null;
  private engine: WebAssembly.Module | null = null;
  private pending = new Map<number, PendingCall>();
  private activeRpc: { callId: number; rpcId: RpcId; method: string; startedAt: number } | null = null;
  private cachedFiles = new Map<string, Uint8Array>();
  private savedSession: { state: string; parts: Map<string, Uint8Array> } | null = null;
  /** Commands that finished after `savedSession` was taken: a new engine does not have them. */
  private unsavedRuns = 0;
  /** The user knows that `savedSession` is behind. */
  private toldNotKept = false;
  private readonly noticeListeners = new Set<(message: string) => void>();
  private currentSessionId: string | null = null;
  private closed = false;
  /** The start in progress, whatever asked for it: there is never a second one beside it. */
  private connecting: Promise<unknown> | null = null;
  /** Ends the start in progress. */
  private abortStart: ((reason: Error) => void) | null = null;

  constructor(options: WasmWorkerTransportOptions = {}) {
    this.wasmBaseUrl = options.wasmBaseUrl ?? defaultWasmBaseUrl();
    this.seedTutorials = options.seedTutorials ?? true;
    this.workerFactory = options.workerFactory ?? defaultWorkerFactory;
    this.retryDelaysMs = options.retryDelaysMs ?? [1_000, 3_000, 9_000];
    this.fetch = options.fetch ?? ((...args) => globalThis.fetch(...args));
  }

  get status(): ConnectionStatus {
    return this.statusHub.value;
  }

  get sessionId(): string | null {
    return this.currentSessionId;
  }

  nextId(): RpcId {
    this.idCounter += 1;
    return `${this.idPrefix}-${this.idCounter}`;
  }

  onEvent(listener: (event: SessionEvent) => void): Unsubscribe {
    return this.eventHub.subscribe(listener);
  }

  onStatus(listener: (status: ConnectionStatus) => void): Unsubscribe {
    return this.statusHub.subscribe(listener);
  }

  onSessionChange(listener: (sessionId: string) => void): Unsubscribe {
    return this.sessionHub.subscribe(listener);
  }

  onNotice(listener: (message: string) => void): Unsubscribe {
    this.noticeListeners.add(listener);
    return () => {
      this.noticeListeners.delete(listener);
    };
  }

  async connect(): Promise<void> {
    if (this.closed) {
      throw new TransportError("closed", "WASM transport is closed");
    }
    if (this.worker && this.status.state === "connected") return;
    if (this.connecting) {
      await this.connecting;
      return;
    }

    this.statusHub.set({ state: "connecting" });
    try {
      // After a restart that failed the page still has everything: go on from there.
      const recovery = await this.starting(this.holdsSession() ? this.recover() : this.boot(), true);
      const notice = restartNotice(recovery);
      if (notice) this.tell(notice);
    } catch (err) {
      const message = err instanceof Error ? err.message : String(err);
      if (!this.closed) this.statusHub.set({ state: "error", detail: message });
      throw err instanceof TransportError ? err : new TransportError("network", message);
    }
  }

  close(): void {
    this.closed = true;
    this.abortStart?.(new TransportError("closed", "WASM transport closed"));
    this.failAllPending(new TransportError("closed", "WASM transport closed"));
    if (this.worker) {
      this.worker.terminate();
      this.worker = null;
    }
    this.activeRpc = null;
    this.statusHub.set({ state: "closed" });
  }

  async request<T = unknown>(
    method: string,
    params?: Record<string, unknown>,
    options?: RequestOptions,
  ): Promise<T> {
    if (this.closed) throw new TransportError("closed", "WASM transport is closed");
    if (!this.worker) await this.connect();
    const id = options?.id ?? this.nextId();
    const envelope = buildRequest(id, method, params);
    const callId = ++this.callCounter;
    const startedAt = Date.now();
    const isExec = method === "session.eval" || method === "session.run_file";
    if (isExec) {
      this.activeRpc = { callId, rpcId: id, method, startedAt };
    }

    const result = await new Promise<T>((resolve, reject) => {
      this.pending.set(callId, {
        kind: "rpc",
        method,
        rpcId: id,
        startedAt,
        resolve: resolve as (v: unknown) => void,
        reject,
      });
      this.worker!.postMessage({
        type: "rpc",
        callId,
        requestJson: JSON.stringify(envelope),
      });
    }).finally(() => {
      if (this.activeRpc?.callId === callId) {
        this.activeRpc = null;
      }
    });

    const resultObj =
      result && typeof result === "object" ? (result as unknown as Record<string, unknown>) : null;

    // Implement non-blocking JS wait for timed `events.poll` since WASM cannot park/block threads.
    if (
      method === "events.poll" &&
      params &&
      typeof params.timeout_ms === "number" &&
      params.timeout_ms > 0 &&
      resultObj &&
      Array.isArray(resultObj.events) &&
      resultObj.events.length === 0
    ) {
      await this.waitForEventOrTimeout(Math.min(params.timeout_ms, 30_000));
      if (!this.closed && this.worker) {
        return this.request<T>("events.poll", { ...params, timeout_ms: 0 });
      }
    }

    // Keep cachedFiles + savedSession synchronously committed BEFORE returning to caller so
    // an immediate subsequent Cancel-restart never drops acknowledged files or session state.
    if (method === "files.write_do" && params && typeof params.content === "string") {
      const canonicalPath =
        resultObj && typeof resultObj.path === "string"
          ? resultObj.path
          : typeof params.path === "string"
            ? params.path
            : null;
      if (canonicalPath) {
        this.cachedFiles.set(canonicalPath, new TextEncoder().encode(params.content));
      }
    } else if (method === "files.save_dta") {
      if (!this.closed && this.worker) {
        await this.syncWorkspaceCache();
      }
    } else if (
      COMMANDS.has(method) &&
      !this.closed &&
      this.worker
    ) {
      this.unsavedRuns += 1;
      await this.syncWorkspaceCache();
    }
    return result;
  }

  async cancel(): Promise<CancelResult> {
    const running = this.activeRpc;
    if (!running || !this.worker) {
      return { requested: false, request_id: null };
    }

    // Terminate the busy worker immediately so the UI unlocks without needing SharedArrayBuffer.
    const pendingCall = this.pending.get(running.callId);
    this.pending.delete(running.callId);
    this.activeRpc = null;

    this.worker.terminate();
    this.worker = null;

    // Reject any other queued calls with closed, then respawn and restore last committed checkpoint.
    this.failAllPending(new TransportError("closed", "worker restarted after cancel"));

    this.statusHub.set({ state: "reconnecting", detail: "Restarting browser engine after cancel" });
    let recovery: Recovery;
    try {
      recovery = await this.starting(this.recover(JSON.stringify(running.rpcId)));
    } catch (err) {
      // ALWAYS settle the interrupted execution call even if worker respawn fails (e.g. expired
      // auth cookie or offline network), so caller promises never dangle indefinitely.
      const detail = err instanceof Error ? err.message : String(err);
      if (!this.closed) this.statusHub.set({ state: "error", detail });
      if (pendingCall) {
        pendingCall.reject(
          err instanceof TransportError
            ? err
            : new TransportError("network", `Failed to restart WASM worker after cancel: ${detail}`),
        );
      }
      throw err;
    }

    const { restoredSummary } = recovery;
    if (!restoredSummary?.cancelled_seq) {
      const seq = ++this.syntheticEventSeq;
      this.eventHub.dispatch({
        seq,
        request_id: running.rpcId,
        kind: "cancelled",
        data: { rc: 1, message: "--Break--" },
      });
    }

    if (pendingCall) {
      const cancelledResult: ExecResult = {
        rc: 1,
        ok: false,
        cancelled: true,
        output: "",
        output_truncated: false,
        error: { rc: 1, message: "--Break--" },
        dataset_revision: restoredSummary?.dataset_revision ?? 0,
        structural_revision: restoredSummary?.structural_revision ?? 0,
        n_obs: restoredSummary?.n_obs ?? 0,
        n_vars: restoredSummary?.n_vars ?? 0,
        estimation_changed: false,
        estimation_card: null,
        plots_added: [],
        windows: [],
        duration_ms: Math.max(0, Date.now() - running.startedAt),
      };
      pendingCall.resolve(cancelledResult);
    }

    await this.announceSession(restoredSummary !== null, restartNotice(recovery));
    return { requested: true, request_id: running.rpcId };
  }

  async uploadFiles(files: ReadonlyArray<WorkspaceUploadFile>): Promise<string[]> {
    if (this.closed) throw new TransportError("closed", "WASM transport is closed");
    if (!this.worker) await this.connect();
    const uploaded: string[] = [];
    for (const file of files) {
      const copyForCache = new Uint8Array(file.bytes);
      const copyForWorker = new Uint8Array(file.bytes);
      const callId = ++this.callCounter;
      const relPath = await new Promise<string>((resolve, reject) => {
        this.pending.set(callId, {
          kind: "upload",
          startedAt: Date.now(),
          resolve: resolve as (v: unknown) => void,
          reject,
        });
        this.worker!.postMessage(
          { type: "upload", callId, path: file.path, bytes: copyForWorker },
          [copyForWorker.buffer],
        );
      });
      this.cachedFiles.set(relPath, copyForCache);
      uploaded.push(relPath);
    }
    return uploaded;
  }

  async downloadFile(path: string): Promise<Uint8Array> {
    if (this.closed) throw new TransportError("closed", "WASM transport is closed");
    if (!this.worker) await this.connect();
    const callId = ++this.callCounter;
    return new Promise<Uint8Array>((resolve, reject) => {
      this.pending.set(callId, {
        kind: "download",
        startedAt: Date.now(),
        resolve: resolve as (v: unknown) => void,
        reject,
      });
      this.worker!.postMessage({ type: "download", callId, path });
    });
  }

  async deleteFile(path: string): Promise<void> {
    if (this.closed) throw new TransportError("closed", "WASM transport is closed");
    if (!this.worker) await this.connect();
    const callId = ++this.callCounter;
    const canonicalPath = await new Promise<string | undefined>((resolve, reject) => {
      this.pending.set(callId, {
        kind: "delete",
        startedAt: Date.now(),
        resolve: resolve as (v: unknown) => void,
        reject,
      });
      this.worker!.postMessage({ type: "delete", callId, path });
    });
    this.cachedFiles.delete(canonicalPath ?? path);
  }

  async listWorkspaceFiles(): Promise<WorkspaceFileSummary[]> {
    if (this.closed) throw new TransportError("closed", "WASM transport is closed");
    if (!this.worker) await this.connect();
    const callId = ++this.callCounter;
    return new Promise<WorkspaceFileSummary[]>((resolve, reject) => {
      this.pending.set(callId, {
        kind: "list_files",
        startedAt: Date.now(),
        resolve: resolve as (v: unknown) => void,
        reject,
      });
      this.worker!.postMessage({ type: "list_files", callId });
    });
  }

  private async probeSession(): Promise<SessionInfo> {
    const info = await this.request<SessionInfo>("session.info");
    if (info.protocol_version !== PROTOCOL_VERSION) {
      throw new TransportError(
        "protocol",
        `WASM engine speaks protocol ${info.protocol_version}; expected ${PROTOCOL_VERSION}`,
      );
    }
    return info;
  }

  /**
   * Report the engine that just started as a session of its own: also after a recovery, since
   * revisions can repeat there with other data. `continued`: it numbers its events from where the
   * engine before it stopped.
   */
  private async announceSession(continued: boolean, notice: string | null = null): Promise<void> {
    const info = await this.probeSession();
    const sessionKey = `${info.session_id}-gen-${this.generation}`;
    this.currentSessionId = sessionKey;
    // A restored engine goes back to the number its last copy had, and uses the later ones again.
    this.eventHub.reset(continued ? info.last_event_seq : 0);
    this.sessionHub.enter(sessionKey);
    this.sessionHub.announce();
    this.statusHub.set({ state: "connected", channel: "worker" });
    if (notice) this.tell(notice);
  }

  private tell(notice: string): void {
    for (const listener of [...this.noticeListeners]) listener(notice);
  }

  /** Whether a reload of the page would lose something. */
  private holdsSession(): boolean {
    return this.savedSession !== null || this.cachedFiles.size > 0;
  }

  /** Let everything that needs an engine wait for this start, and for its session if `announce`. */
  private async starting(start: Promise<Recovery>, announce = false): Promise<Recovery> {
    const whole = start.then(async (recovery) => {
      if (announce) await this.announceSession(recovery.restoredSummary !== null);
      return recovery;
    });
    this.connecting = whole;
    try {
      return await whole;
    } finally {
      this.connecting = null;
    }
  }

  /** Start the first engine of the page. */
  private async boot(): Promise<Recovery> {
    await this.startEngine("nothing");
    return { restoredSummary: null, undone: 0, lost: false };
  }

  async importWorkspaceData(path: string): Promise<{
    path: string;
    n_obs: number;
    n_vars: number;
    dataset_revision: number;
    structural_revision: number;
  }> {
    if (this.closed) throw new TransportError("closed", "WASM transport is closed");
    if (!this.worker) await this.connect();
    const callId = ++this.callCounter;
    const raw = await new Promise<string>((resolve, reject) => {
      this.pending.set(callId, {
        kind: "import_data",
        startedAt: Date.now(),
        resolve: resolve as (v: unknown) => void,
        reject,
      });
      this.worker!.postMessage({ type: "import_data", callId, path });
    });
    const parsed = JSON.parse(raw) as {
      path: string;
      n_obs: number;
      n_vars: number;
      dataset_revision: number;
      structural_revision: number;
    };
    if (!this.closed && this.worker) {
      this.unsavedRuns += 1;
      await this.syncWorkspaceCache();
    }
    return parsed;
  }

  private waitForEventOrTimeout(timeoutMs: number): Promise<void> {
    return new Promise((resolve) => {
      let done = false;
      const finish = () => {
        if (done) return;
        done = true;
        clearTimeout(timer);
        unsub();
        resolve();
      };
      const unsub = this.eventHub.subscribe(() => finish());
      const timer = setTimeout(finish, timeoutMs);
    });
  }

  /**
   * Start a new engine with the files and the session the page kept. A session that cannot be
   * loaded is given up: an empty engine the user knows to be empty is better than none.
   */
  private async recover(cancelledRequestIdJson?: string): Promise<Recovery> {
    let restoredSummary: RestoredCheckpointSummary | null = null;
    let lost = false;
    try {
      restoredSummary = await this.startEngine("session", cancelledRequestIdJson);
    } catch (err) {
      if (!(err instanceof SessionRestoreError)) throw err;
      await this.startEngine("files");
      // Only now: without any engine nothing is given up yet.
      this.savedSession = null;
      lost = true;
    }
    const undone = this.unsavedRuns;
    this.unsavedRuns = 0;
    this.toldNotKept = false;
    return { restoredSummary, undone, lost };
  }

  /**
   * Start an engine. When there is none (a file did not arrive, say) try again a few times, with
   * a longer pause each time, but not when the server refuses this user.
   */
  private async startEngine(
    restore: Restore,
    cancelledRequestIdJson?: string,
  ): Promise<RestoredCheckpointSummary | null> {
    for (let attempt = 0; ; attempt += 1) {
      try {
        const summary = await this.spawnWorker(restore, cancelledRequestIdJson);
        if (restore === "nothing" && this.seedTutorials) await this.syncWorkspaceCache();
        if (!this.worker) throw new EngineStartError("it crashed", false, true);
        return summary;
      } catch (reason) {
        // The page itself has no memory for another copy of the data.
        const err =
          reason instanceof RangeError ? new EngineStartError(reason.message, false, true) : reason;
        if (!(err instanceof EngineStartError)) throw err;
        const refused = err.again && (await this.signInRefused());
        if (this.closed) throw new TransportError("closed", "WASM transport closed");
        if (refused || !err.again || attempt >= this.retryDelaysMs.length) {
          throw new TransportError("network", this.startFailure(refused, err));
        }
        this.statusHub.set({ state: "reconnecting", attempt: attempt + 1, detail: err.message });
        await this.pause(this.retryDelaysMs[attempt]);
      }
    }
  }

  /** Neither a worker nor an import says why it did not load, so ask for one of the files. */
  private async signInRefused(): Promise<boolean> {
    try {
      const { status } = await this.fetch(`${this.wasmBaseUrl}rustata_wasm.js`, {
        method: "HEAD",
        signal: AbortSignal.timeout(10_000),
      });
      return status === 401 || status === 403;
    } catch {
      return false;
    }
  }

  private startFailure(refused: boolean, err: EngineStartError): string {
    const what = refused
      ? "The browser engine could not be loaded because you are no longer signed in. " +
        "Sign in again in another tab, then choose Try again."
      : err.again
        ? "The browser engine could not be loaded. Check your connection, then choose Try again."
        : err.crashed
          ? `The browser engine could not start${this.holdsSession() ? " again" : ""}, most likely ` +
            "because there is not enough memory. Close other tabs, then choose Try again."
          : `The browser engine does not start in this browser (${err.message}).`;
    return this.holdsSession()
      ? `${what} Your data and files are still in this tab: do not close or reload it.`
      : what;
  }

  private pause(ms: number): Promise<void> {
    return new Promise((resolve, reject) => {
      const done = () => {
        this.abortStart = null;
        resolve();
      };
      const timer = setTimeout(done, ms);
      this.abortStart = (reason) => {
        clearTimeout(timer);
        this.abortStart = null;
        reject(reason);
      };
    });
  }

  private spawnWorker(
    restore: Restore,
    cancelledRequestIdJson?: string,
  ): Promise<RestoredCheckpointSummary | null> {
    // One that runs but could not be used: the page has a single engine.
    this.worker?.terminate();
    this.worker = null;
    this.generation += 1;
    const restoreFiles: Array<{ path: string; bytes: Uint8Array }> = [];
    const transfer: Transferable[] = [];
    if (restore !== "nothing") {
      for (const [path, bytes] of this.cachedFiles.entries()) {
        const copy = new Uint8Array(bytes);
        restoreFiles.push({ path, bytes: copy });
        transfer.push(copy.buffer);
      }
    }
    let restoreSession: SessionSnapshot | undefined;
    if (restore === "session" && this.savedSession) {
      const parts: SessionPart[] = [];
      for (const [name, bytes] of this.savedSession.parts) {
        const copy = new Uint8Array(bytes);
        parts.push({ name, bytes: copy });
        transfer.push(copy.buffer);
      }
      restoreSession = { state: this.savedSession.state, parts };
    }

    const worker = this.workerFactory();
    return new Promise<RestoredCheckpointSummary | null>((resolve, reject) => {
      const fail = (reason: Error) => {
        this.abortStart = null;
        worker.onmessage = null;
        worker.onerror = null;
        worker.terminate();
        reject(reason);
      };
      this.abortStart = fail;
      let kept = false;
      worker.onmessage = (event: MessageEvent<WorkerOutboundMessage>) => {
        const msg = event.data;
        switch (msg.type) {
          case "engine":
            this.engine = msg.module;
            return;
          case "ready":
            this.abortStart = null;
            this.worker = worker;
            // What a worker that was stopped still had to say is not about the one after it.
            worker.onmessage = (ev) => {
              if (this.worker === worker) this.handleMessage(ev.data);
            };
            worker.onerror = () => {
              if (this.worker !== worker) return;
              const [oldest] = this.pending;
              if (oldest) this.pending.delete(oldest[0]);
              void this.crashed(oldest?.[1]);
            };
            resolve(msg.restoredSummary ?? null);
            return;
          case "init_error":
            if (msg.stage === "session") {
              fail(new SessionRestoreError("network", msg.message));
              return;
            }
            // An engine the page kept gets a second chance as a new download, that one does not.
            // Neither helps against a crash.
            if (msg.stage === "engine" && !msg.crashed) this.engine = null;
            fail(
              new EngineStartError(
                msg.message,
                msg.stage === "load" || (kept && !msg.crashed),
                msg.crashed,
              ),
            );
            return;
          default:
            this.handleMessage(msg);
        }
      };
      // An error event for a script that did not load has no message.
      worker.onerror = (err: ErrorEvent) =>
        fail(new EngineStartError(err.message || "a script did not load", true));

      const init: WorkerInboundMessage = {
        type: "init",
        wasmBaseUrl: this.wasmBaseUrl,
        seedTutorials: restore === "nothing" && this.seedTutorials,
        restoreFiles: restore === "nothing" ? undefined : restoreFiles,
        restoreSession,
        cancelledRequestIdJson,
      };
      if (this.engine) {
        try {
          worker.postMessage({ ...init, engine: this.engine }, transfer);
          kept = true;
          return;
        } catch {
          // A module that cannot be posted. Nothing was transferred: go on without it.
          this.engine = null;
        }
      }
      try {
        worker.postMessage(init, transfer);
      } catch (err) {
        fail(err as Error);
      }
    });
  }

  /**
   * The engine broke down during `call`. Start a new one from what the page kept, and only then say
   * what happened and what is back: to the caller, and also to the user if the caller is one that
   * may not show its errors.
   */
  private async crashed(call: PendingCall | undefined): Promise<void> {
    this.worker?.terminate();
    this.worker = null;
    this.activeRpc = null;
    const gone = new TransportError("closed", "The browser engine stopped.");
    // The command before a snapshot is over: its result does not wait for the restart.
    if (call?.kind === "snapshot") call.reject(gone);
    this.failAllPending(gone);
    if (this.closed) {
      call?.reject(gone);
      return;
    }
    if (this.connecting) {
      // The engine of a start that is not over: that start fails, and whoever asked for it says so.
      const failure = this.startFailure(false, new EngineStartError("it crashed", false, true));
      call?.reject(new TransportError("engine_crash", failure));
      return;
    }
    const command = isCommand(call);
    const shown = command || call?.kind === "upload" || call?.kind === "download";
    const explain = (outcome: string) =>
      new TransportError("engine_crash", `${crashedWhile(call)} ${CRASH_REASON} ${outcome}`);
    if (!command) {
      // The workbench reports a command that failed itself.
      emitWorkbenchTelemetry("workbench_exception", "wasm", {
        error_type: "transport_error",
        error_category: "engine_crash",
        rc: null,
      });
    }
    this.statusHub.set({ state: "reconnecting", detail: "Restarting the browser engine" });
    try {
      const error = explain(crashOutcome(command, await this.starting(this.recover(), true)));
      call?.reject(error);
      if (!shown) this.tell(error.message);
    } catch (err) {
      const detail = err instanceof Error ? err.message : String(err);
      call?.reject(this.closed ? err : explain(detail));
      if (!this.closed) this.statusHub.set({ state: "error", detail });
    }
  }

  private handleMessage(msg: WorkerOutboundMessage): void {
    if (msg.type === "event") {
      const parsed = parseEvent(msg.payload);
      if (parsed) {
        this.syntheticEventSeq = Math.max(this.syntheticEventSeq, parsed.seq + 1);
        this.eventHub.dispatch(parsed);
      }
      return;
    }
    if (msg.type === "engine" || msg.type === "ready" || msg.type === "init_error") return;

    const pending = this.pending.get(msg.callId);
    if (!pending) return;
    this.pending.delete(msg.callId);

    if (msg.type === "fatal") {
      void this.crashed(pending);
      return;
    }

    if (msg.type === "error") {
      pending.reject(new TransportError("protocol", msg.message));
      return;
    }

    switch (msg.type) {
      case "rpc_result": {
        try {
          const decoded = JSON.parse(msg.responseJson);
          const response = parseResponse(decoded);
          pending.resolve(unwrapResponse(response));
        } catch (err) {
          pending.reject(err);
        }
        return;
      }
      case "upload_result":
        pending.resolve(msg.path);
        return;
      case "download_result":
        pending.resolve(msg.bytes);
        return;
      case "delete_result":
        pending.resolve(msg.path);
        return;
      case "list_files_result":
        pending.resolve(msg.files);
        return;
      case "snapshot_result":
        pending.resolve({
          files: msg.files,
          deletedPaths: msg.deletedPaths ?? [],
          delta: msg.delta === true,
          session: msg.session,
        });
        return;
      case "import_data_result":
        pending.resolve(msg.resultJson);
        return;
    }
  }

  private async syncWorkspaceCache(full = false): Promise<void> {
    if (!this.worker || this.activeRpc || this.closed) return;
    const kept = this.savedSession?.parts ?? new Map<string, Uint8Array>();
    try {
      const callId = ++this.callCounter;
      const snap = await new Promise<{
        files: Array<{ path: string; bytes: Uint8Array }>;
        deletedPaths: string[];
        delta: boolean;
        session?: SessionSnapshot & { partNames: string[] };
      }>((resolve, reject) => {
        this.pending.set(callId, {
          kind: "snapshot",
          startedAt: Date.now(),
          resolve: resolve as (v: unknown) => void,
          reject,
        });
        this.worker!.postMessage({
          type: "snapshot",
          callId,
          full: full || undefined,
          haveParts: [...kept.keys()],
        });
      });
      if (snap.delta) {
        for (const deleted of snap.deletedPaths) {
          this.cachedFiles.delete(deleted);
        }
        for (const file of snap.files) {
          this.cachedFiles.set(file.path, file.bytes);
        }
      } else {
        this.cachedFiles.clear();
        for (const file of snap.files) {
          this.cachedFiles.set(file.path, file.bytes);
        }
      }
      if (snap.session) {
        const sent = new Map(snap.session.parts.map((part) => [part.name, part.bytes]));
        const parts = new Map<string, Uint8Array>();
        for (const name of snap.session.partNames) {
          const bytes = sent.get(name) ?? kept.get(name);
          if (!bytes) throw new Error(`the engine did not send session part ${name}`);
          parts.set(name, bytes);
        }
        this.savedSession = { state: snap.session.state, parts };
        this.unsavedRuns = 0;
        this.toldNotKept = false;
        return;
      }
    } catch {
      // The older snapshot stays. `unsavedRuns` remembers what it does not have.
    }
    // An engine that is gone comes back with a notice of its own.
    if (this.worker && this.unsavedRuns > 0 && !this.toldNotKept) {
      this.toldNotKept = true;
      this.tell(NOT_KEPT);
    }
  }

  private failAllPending(error: unknown): void {
    const entries = [...this.pending.values()];
    this.pending.clear();
    for (const pending of entries) {
      pending.reject(error);
    }
  }
}
