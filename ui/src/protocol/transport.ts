/**
 * The transport seam of the workbench. `rustata-cli serve` (browser) and the Tauri shell
 * (desktop) speak the same JSON-RPC 2.0 protocol; everything above this interface is shared.
 */

import { EVENT_METHOD, ErrorCodes, JSONRPC_VERSION, PROTOCOL_VERSION } from "./constants";
import type {
  CancelResult,
  RpcErrorObject,
  RpcId,
  RpcRequest,
  RpcResponse,
  SessionEvent,
} from "./types";

export type ConnectionState =
  /** Not started. */
  | "idle"
  /** First connection attempt in flight. */
  | "connecting"
  /** Requests and events are flowing. */
  | "connected"
  /** The connection dropped; retrying with backoff. */
  | "reconnecting"
  /** The server refused the credentials (or there are none): a token is needed. */
  | "unauthenticated"
  /** The server refused this origin or host, or speaks another protocol version. */
  | "error"
  /** Closed on purpose. */
  | "closed";

export interface ConnectionStatus {
  state: ConnectionState;
  /** How events arrive while connected: pushed over the socket, long-polled over HTTP, IPC, or Web Worker. */
  channel?: "ws" | "http" | "ipc" | "worker";
  /** Human-readable reason for `error`, `unauthenticated` and `reconnecting`. */
  detail?: string;
  /** Reconnect attempt counter (1-based) while `reconnecting`. */
  attempt?: number;
}

export interface RequestOptions {
  /**
   * Request id to use. Callers that correlate streamed events with a request reserve the id
   * first (`nextId()`), register interest, then send.
   */
  id?: RpcId;
}

/** A file the desktop shell asks the workbench to open (double-click, "Open With", menu). */
export interface OpenFileRequest {
  path: string;
  kind: "dta" | "do";
}

/**
 * A click on a native menu item the desktop shell routes to the workbench
 * (`rustata://menu-action`). `action` is the menu item id; `checked` is a check item's state
 * after the click.
 */
export interface MenuActionEvent {
  action: string;
  checked?: boolean;
}

/**
 * What the workbench reports to the desktop shell so the native menu can enable, disable and
 * check its items (`MenuState` in `crates/rustata-app/src/menu.rs`, field for field).
 */
export interface MenuState {
  connected: boolean;
  /** A command is executing: the shell asks the workbench before it quits. */
  running: boolean;
  /** The do-file is unnamed or has unsaved changes. */
  canSave: boolean;
  /** The do-file has unsaved changes: the shell asks before it quits then, too. */
  unsaved: boolean;
  /** The dataset in memory has unsaved changes: the shell asks before it quits then, too. */
  dataChanged: boolean;
  docEmpty: boolean;
  /** Estimation results are in memory. */
  hasEstimates: boolean;
  hasEsample: boolean;
  valueLabels: boolean;
  esampleHighlight: boolean;
  theme: "system" | "light" | "dark";
}

/**
 * What the desktop shell knows about a newer version of the app (`UpdateSnapshot` in
 * `crates/rustata-app/src/update.rs`, field for field).
 */
export interface AppUpdate {
  /** `ready`: downloaded and checked, installed on restart. */
  phase: "none" | "available" | "downloading" | "ready" | "installing";
  /** The newer version, in every phase but `none`. */
  version: string | null;
  /** The running version. */
  current: string;
  /** Share downloaded, while downloading and when the size is known. */
  percent: number | null;
  /** False when this copy cannot replace itself: the downloads page opens instead. */
  installs: boolean;
  /** Why the last download or installation did not finish. */
  error: string | null;
  /** Whether the app looks for a newer version on its own. */
  automatic: boolean;
  /** Why this copy never looks for one, so that `automatic` cannot be turned on. */
  off: string | null;
}

export type Unsubscribe = () => void;

export interface WorkspaceUploadFile {
  path: string;
  bytes: Uint8Array;
}

export interface WorkspaceFileSummary {
  path: string;
  size: number;
}

export interface ProtocolTransport {
  readonly kind: "websocket" | "tauri" | "wasm";
  readonly status: ConnectionStatus;
  /**
   * Id of the session the transport is connected to, as its own `session.info` probe reported
   * it; null until the first connect.
   */
  readonly sessionId?: string | null;
  /** Establish the connection. Rejects with a {@link TransportError} when it cannot. */
  connect(): Promise<void>;
  close(): void;
  /** A fresh, client-unique request id. */
  nextId(): RpcId;
  /** Send one request and resolve with its `result`, or reject with {@link RpcError}. */
  request<T = unknown>(
    method: string,
    params?: Record<string, unknown>,
    options?: RequestOptions,
  ): Promise<T>;
  /**
   * `session.cancel`, sent out of band so it can never queue behind the request it interrupts.
   */
  cancel(): Promise<CancelResult>;
  onEvent(listener: (event: SessionEvent) => void): Unsubscribe;
  onStatus(listener: (status: ConnectionStatus) => void): Unsubscribe;
  /**
   * Called when a connect finds a session other than the one before it: the first session, and
   * later any replacement (the server restarted). Nothing kept from the previous session, such
   * as cached rows, describes the new one. The listener runs before the status turns
   * `connected`.
   */
  onSessionChange?(listener: (sessionId: string) => void): Unsubscribe;
  /**
   * Something the user has to know that belongs to no request: the engine was replaced and part
   * of the session is gone (WASM transport only). `message` is ready to be shown.
   */
  onNotice?(listener: (message: string) => void): Unsubscribe;
  /** Exchange a bearer token for a session, then connect (browser transport only). */
  authenticate?(token: string): Promise<void>;
  /** Desktop file-open requests (Tauri transport only). */
  onOpenFile?(listener: (file: OpenFileRequest) => void): Unsubscribe;
  /** Native menu clicks routed to the workbench (Tauri transport only). */
  onMenuAction?(listener: (event: MenuActionEvent) => void): Unsubscribe;
  /**
   * Tell the desktop shell what the native menu should show (Tauri transport only). Never
   * rejects: a shell without the command is simply not told.
   */
  reportMenuState?(state: MenuState): Promise<void>;
  /** What to show about a newer version of the app, now and on every change (Tauri only). */
  onUpdate?(listener: (update: AppUpdate) => void): Unsubscribe;
  /**
   * Download the newer version, or open the downloads page (Tauri transport only). Resolves with
   * how that ended; `none` when the version is no longer offered.
   */
  startUpdate?(): Promise<AppUpdate | null>;
  /**
   * Install the downloaded version and restart the app (Tauri transport only). Everything in
   * memory is gone then; the caller has settled that with the user.
   */
  restartToUpdate?(): Promise<void>;
  /** End the app (Tauri transport only). The caller has settled what is lost with the user. */
  quit?(): Promise<void>;
  /** Look for a newer version every few hours, or only when asked (Tauri transport only). */
  setAutomaticUpdates?(automatic: boolean): Promise<AppUpdate | null>;
  /** Upload binary or text files into the browser WASM virtual workspace (WASM transport only). */
  uploadFiles?(files: ReadonlyArray<WorkspaceUploadFile>): Promise<string[]>;
  /** Read raw bytes of a file from the browser WASM virtual workspace (WASM transport only). */
  downloadFile?(path: string): Promise<Uint8Array>;
  /** Delete a file from the browser WASM virtual workspace (WASM transport only). */
  deleteFile?(path: string): Promise<void>;
  /** List all files currently stored in the browser WASM virtual workspace (WASM transport only). */
  listWorkspaceFiles?(): Promise<WorkspaceFileSummary[]>;
  /**
   * Import a workspace-rooted CSV/TSV/Excel dataset directly by literal path (immune to `cd` and
   * Stata string interpolation; WASM transport only).
   */
  importWorkspaceData?(path: string): Promise<{
    path: string;
    n_obs: number;
    n_vars: number;
    dataset_revision: number;
    structural_revision: number;
  }>;
}

/** A JSON-RPC error response. */
export class RpcError extends Error {
  readonly code: number;
  readonly data: unknown;

  constructor(error: RpcErrorObject) {
    super(error.message);
    this.name = "RpcError";
    this.code = error.code;
    this.data = error.data;
  }

  /** The Stata return code carried in `data.rc`, when there is one (601, 603, ...). */
  get rc(): number | undefined {
    const data = this.data;
    if (data && typeof data === "object" && "rc" in data) {
      const rc = (data as { rc: unknown }).rc;
      if (typeof rc === "number") return rc;
    }
    return undefined;
  }

  get isWorkspaceDenied(): boolean {
    return this.code === ErrorCodes.WORKSPACE_DENIED;
  }
}

export type TransportErrorKind =
  /** Missing, wrong or expired credentials (HTTP 401). */
  | "unauthenticated"
  /** Host or Origin rejected (HTTP 403). */
  | "forbidden"
  /** The message exceeds the transport size limit (HTTP 413 / WebSocket 1009). */
  | "too_large"
  /** The server could not be reached. */
  | "network"
  /** The connection closed before the response arrived. */
  | "closed"
  /** The engine in the browser broke down, out of memory for example, and its work is undone. */
  | "engine_crash"
  /** The peer sent something that is not protocol 1.0. */
  | "protocol";

/** A failure of the transport itself (as opposed to an error response from the session). */
export class TransportError extends Error {
  readonly kind: TransportErrorKind;
  readonly status?: number;

  constructor(kind: TransportErrorKind, message: string, status?: number) {
    super(message);
    this.name = "TransportError";
    this.kind = kind;
    this.status = status;
  }
}

/** Build a protocol 1.0 request envelope. `params` is omitted when there are none. */
export function buildRequest(
  id: RpcId,
  method: string,
  params?: Record<string, unknown>,
): RpcRequest {
  const request: RpcRequest = {
    jsonrpc: JSONRPC_VERSION,
    protocol_version: PROTOCOL_VERSION,
    id,
    method,
  };
  if (params !== undefined) request.params = params;
  return request;
}

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** Validate a decoded value as a JSON-RPC response envelope. */
export function parseResponse(value: unknown): RpcResponse {
  if (!isObject(value) || value.jsonrpc !== JSONRPC_VERSION || !("id" in value)) {
    throw new TransportError("protocol", "received a message that is not a JSON-RPC 2.0 response");
  }
  const hasResult = "result" in value;
  const hasError = isObject(value.error);
  if (hasResult === hasError) {
    throw new TransportError(
      "protocol",
      "a JSON-RPC response must carry exactly one of result / error",
    );
  }
  return value as unknown as RpcResponse;
}

/** Resolve a response envelope to its result, or throw its {@link RpcError}. */
export function unwrapResponse<T>(response: RpcResponse): T {
  if (response.error) throw new RpcError(response.error);
  return response.result as T;
}

const EVENT_KINDS = new Set(["output", "state_changed", "plot_added", "cancelled", "error"]);

/**
 * Decode a pushed event. Accepts the notification envelope
 * (`{"jsonrpc":"2.0","method":"event","params":{...}}`) and the bare event object that
 * `events.poll` returns; anything else yields null.
 */
export function parseEvent(value: unknown): SessionEvent | null {
  if (!isObject(value)) return null;
  const body = value.method === EVENT_METHOD && isObject(value.params) ? value.params : value;
  if (typeof body.seq !== "number" || typeof body.kind !== "string") return null;
  if (!EVENT_KINDS.has(body.kind)) return null;
  return {
    seq: body.seq,
    request_id: (body.request_id ?? null) as RpcId,
    kind: body.kind,
    data: body.data,
  } as SessionEvent;
}

/** True when a decoded WebSocket frame is an event notification rather than a response. */
export function isEventNotification(value: unknown): boolean {
  return isObject(value) && value.method === EVENT_METHOD && !("id" in value);
}

/**
 * Fan-out of session events with sequence de-duplication: an event reaches listeners exactly
 * once and in order, whether it arrived by push, by catch-up poll, or both.
 */
export class EventHub {
  private listeners = new Set<(event: SessionEvent) => void>();
  private last = 0;

  /** `seq` of the newest event delivered (the `after` cursor for a catch-up poll). */
  get lastSeq(): number {
    return this.last;
  }

  /** Skip everything up to `seq` (events that predate this client). */
  seed(seq: number): void {
    if (seq > this.last) this.last = seq;
  }

  /** Start over at `seq`: another session numbers its events from 1 again. */
  reset(seq = 0): void {
    this.last = seq;
  }

  /** Deliver `event` unless it was already delivered. */
  dispatch(event: SessionEvent): boolean {
    if (event.seq <= this.last) return false;
    this.last = event.seq;
    for (const listener of [...this.listeners]) listener(event);
    return true;
  }

  subscribe(listener: (event: SessionEvent) => void): Unsubscribe {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }
}

/**
 * Which session a transport is connected to. Sequence numbers, revisions and request ids are
 * only meaningful inside one session, so a transport notes the id its connect probe finds and
 * announces every change of it.
 */
export class SessionHub {
  private listeners = new Set<(sessionId: string) => void>();
  private current: string | null = null;

  /** The session last connected to; null before the first connect. */
  get value(): string | null {
    return this.current;
  }

  /**
   * Note the session a connect probe found: `first` for the first one, `replaced` when it is
   * not the one before it, `same` otherwise. Call {@link announce} once the transport has put
   * its own per-session state in order.
   */
  enter(sessionId: unknown): "first" | "same" | "replaced" {
    const id = typeof sessionId === "string" ? sessionId : "";
    if (this.current === id) return "same";
    const change = this.current === null ? "first" : "replaced";
    this.current = id;
    return change;
  }

  /** Tell the listeners which session is current. */
  announce(): void {
    const id = this.current;
    if (id === null) return;
    for (const listener of [...this.listeners]) listener(id);
  }

  subscribe(listener: (sessionId: string) => void): Unsubscribe {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }
}

/** Tracks and broadcasts the connection status. */
export class StatusHub {
  private listeners = new Set<(status: ConnectionStatus) => void>();
  private current: ConnectionStatus = { state: "idle" };

  get value(): ConnectionStatus {
    return this.current;
  }

  set(status: ConnectionStatus): void {
    const prev = this.current;
    if (
      prev.state === status.state &&
      prev.channel === status.channel &&
      prev.detail === status.detail &&
      prev.attempt === status.attempt
    ) {
      return;
    }
    this.current = status;
    for (const listener of [...this.listeners]) listener(status);
  }

  subscribe(listener: (status: ConnectionStatus) => void): Unsubscribe {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }
}

let clientCounter = 0;

/** A short random prefix so ids from two tabs on one session never collide. */
export function createIdPrefix(): string {
  clientCounter += 1;
  let random = "";
  try {
    const bytes = new Uint8Array(4);
    globalThis.crypto.getRandomValues(bytes);
    random = Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
  } catch {
    random = Math.floor(Math.random() * 0xffffffff)
      .toString(16)
      .padStart(8, "0");
  }
  return `ui${clientCounter}-${random}`;
}

/** UTF-8 byte length of `text`. */
export function byteLength(text: string): number {
  return new TextEncoder().encode(text).length;
}
