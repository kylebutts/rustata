/**
 * The workbench's state and everything that changes it. Framework-agnostic: React reads it
 * through `useSyncExternalStore` (see `hooks.ts`), tests drive it directly.
 *
 * One command runs at a time (the session worker is single-threaded). Each command is a stream
 * entry: its output arrives live through `output` events and is settled by the response, which
 * also carries the regression card and the ids of the plots it drew. Events and the response
 * travel separately (on the desktop always, in the browser while events are polled), so nothing
 * here depends on which of the two arrives first.
 */

import {
  findUniqueCloseVariable,
  findUniqueTokenInCode,
  locateErrorLine,
  parseVariableNotFound,
} from "../editor/stata";
import { downloadBytes, type ThemeChoice } from "../lib/browser";
import { clipOutput } from "../lib/outputBlocks";
import {
  bucketCount,
  emitWorkbenchTelemetry,
  reportedCommands,
  type TelemetryProps,
} from "../lib/telemetry";
import { MENU_ACTIONS, MenuActionDispatcher, QUIT_ACTION } from "../menu/actions";
import { menuStateOf } from "../menu/state";
import { RustataClient } from "../protocol/client";
import { ErrorCodes } from "../protocol/constants";
import {
  RpcError,
  TransportError,
  type AppUpdate,
  type ConnectionStatus,
  type OpenFileRequest,
  type ProtocolTransport,
} from "../protocol/transport";
import type {
  BinaryPackageDiagnostic,
  DatasetMeta,
  EstimationCard,
  ExecResult,
  FileEntry,
  InspectResult,
  PlotSpec,
  RpcId,
  ScalarValue,
  SessionEvent,
  SessionInfo,
  VariableMeta,
  WindowRequest,
  WriteResult,
} from "../protocol/types";
import type { CardExtras } from "../results/exporters";
import type { InspectorTab } from "../testids";

export type RunSource = "editor" | "console" | "file" | "system";
export type EntryStatus = "running" | "ok" | "error" | "cancelled";
export type SampleHighlight = "none" | "included" | "dropped";

export interface RunOrigin {
  loadId: number;
  docRevision: number;
  path: string | null;
  code: string;
  firstLine: number;
  /** Character offset in the editor document where `code` begins. */
  selectionOffset: number;
  locatedLine: number | null;
  locatedBasis: "echo" | "token" | "first" | null;
}

export interface StreamEntry {
  key: string;
  /**
   * The session the command ran in (`session_id`); null until the session has said which one
   * it is. `requestId` names the command inside that session only.
   */
  sessionId: string | null;
  requestId: RpcId;
  source: RunSource;
  /** The code that ran, or a description of the action (`use "data/auto.dta", clear`). */
  code: string;
  status: EntryStatus;
  output: string;
  outputTruncated: boolean;
  rc: number | null;
  message: string | null;
  diagnostic: BinaryPackageDiagnostic | null;
  card: EstimationCard | null;
  /** Details of the estimation not on the card (`e(absvars)`, `e(clustvar)`, `num_singletons`, `rkf`, `widstat`). */
  cardExtras: CardExtras | null;
  plots: PlotSpec[];
  /** Editor submission origin for conservative `r(111)` jumps when the document is unchanged. */
  origin: RunOrigin | null;
  startedAt: number;
  durationMs: number | null;
}

export interface HistoryItem {
  key: string;
  code: string;
  status: EntryStatus;
  rc: number | null;
  at: number;
}

export interface EditorDoc {
  /** Workspace-relative path, or null for an unsaved buffer. */
  path: string | null;
  text: string;
  savedText: string;
  /** Bumped when the editor must replace its contents (a file was opened or created). */
  loadId: number;
}

/**
 * New, Open, a restart or Quit was asked for while there is something to lose: the workbench is
 * waiting to hear what to do with it, and everything stays as it is until then.
 */
export interface DiscardPrompt {
  /**
   * What happens once the do-file's unsaved changes are saved or given up. A restart to update
   * also clears the data and results in memory, and asks for that alone when all is saved. Quit
   * asks when only a command is running, too.
   */
  next: { kind: "new" } | { kind: "open"; path: string } | { kind: "restart" } | { kind: "quit" };
  /** True while "Save" is writing the do-file. */
  saving: boolean;
}

export interface EditorDiagnostic {
  /** Zero-based line in the editor document. */
  line: number;
  rc: number;
  message: string;
  /** Exact offending token range in the editor document, when uniquely located. */
  from?: number;
  to?: number;
  /** Exact missing variable token for `r(111)`, when uniquely located. */
  missingVar?: string;
  /** Unique close in-memory variable suggestion for undoable replacement. */
  suggestion?: string;
}

export interface Banner {
  tone: "error" | "warning" | "info";
  message: string;
  rc: number | null;
}

export interface FilesState {
  open: boolean;
  dir: string;
  entries: FileEntry[];
  truncated: boolean;
  loading: boolean;
  error: string | null;
}

export interface WorkbenchState {
  connection: ConnectionStatus;
  transportKind: "websocket" | "tauri" | "wasm";
  /**
   * The session everything below was read from (`session_id`). A reconnect can land in another
   * one (the server restarted); what was read from the old one is dropped when it changes.
   */
  sessionId: string | null;
  session: SessionInfo | null;
  auth: { required: boolean; pending: boolean; error: string | null };
  inspect: InspectResult | null;
  meta: DatasetMeta | null;
  metaLoading: boolean;
  entries: StreamEntry[];
  running: { key: string; requestId: RpcId; cancelRequested: boolean } | null;
  history: HistoryItem[];
  banner: Banner | null;
  doc: EditorDoc;
  /** Bumped on every edit to the open buffer so stale `r(111)` spans are never jumped into. */
  docRevision: number;
  /** Set while New, Open or a restart waits for a decision about what it would discard. */
  discardPrompt: DiscardPrompt | null;
  /** A newer version of the desktop app; null when there is none, and in the browser. */
  update: AppUpdate | null;
  /** The running desktop app and whether it looks for updates; null in the browser. */
  updateChecks: Pick<AppUpdate, "current" | "automatic" | "off"> | null;
  /** True while the settings of the desktop app are shown. */
  settingsOpen: boolean;
  diagnostics: EditorDiagnostic[];
  files: FilesState;
  valueLabels: boolean;
  esampleHighlight: boolean;
  sampleHighlight: SampleHighlight;
  /** Bumped to ask the data browser to bring itself into view. */
  dataFocus: number;
  /** Where the data browser is to go: what `browse` named. */
  dataView: { variable: string | null; observation: number | null; focus: boolean; tick: number };
  /** Bumped to put the cursor into the do-file. */
  editorFocus: number;
  inspectorTab: InspectorTab;
  /** Text handed to the command line (single-click History recall); `tick` changes on every hand-off. */
  consoleDraft: { text: string; tick: number };
  /** Caret-insertion request into Command from Inspector; distinct from single-click History draft. */
  consoleInsert: { text: string; tick: number };
  /** Editor range selection request from clickable `r(111)` in Results. */
  editorJump: { from: number; to: number; tick: number } | null;
}

export interface StoreOptions {
  /** Coalesces streamed output; the default flushes once per frame. */
  schedule?: (flush: () => void) => void;
  now?: () => number;
  /** The clock of the menu-action guard (monotonic milliseconds). */
  menuClock?: () => number;
  /**
   * How long after the last sign of another client's command the session is first asked
   * whether that command is still running (milliseconds).
   */
  externalProbeMs?: number;
}

const MAX_ENTRIES = 300;
const MAX_HISTORY = 500;
/** Output kept per entry; a very long transcript keeps its tail. */
const MAX_OUTPUT_CHARS = 400_000;
/** How far a running command may go past that: a cut at the front moves every line on screen. */
const OUTPUT_SLACK_CHARS = MAX_OUTPUT_CHARS / 4;
/** Request ids remembered as this client's own, so their late events are recognized. */
const MAX_OWN_REQUESTS = 1024;
/** First check on another client's command, and the longest pause between checks. */
const EXTERNAL_PROBE_MS = 500;
const EXTERNAL_PROBE_MAX_MS = 5_000;

export const STARTER_DO =
  "* Rustata do-file\n" +
  "* Ctrl/Cmd+Enter runs selection or line.\n\n";

function initialState(transport: ProtocolTransport): WorkbenchState {
  return {
    connection: transport.status,
    transportKind: transport.kind,
    sessionId: null,
    session: null,
    auth: { required: false, pending: false, error: null },
    inspect: null,
    meta: null,
    metaLoading: false,
    entries: [],
    running: null,
    history: [],
    banner: null,
    doc: { path: null, text: STARTER_DO, savedText: STARTER_DO, loadId: 0 },
    docRevision: 0,
    discardPrompt: null,
    update: null,
    updateChecks: null,
    settingsOpen: false,
    diagnostics: [],
    files: { open: false, dir: ".", entries: [], truncated: false, loading: false, error: null },
    valueLabels: true,
    esampleHighlight: false,
    sampleHighlight: "none",
    dataFocus: 0,
    dataView: { variable: null, observation: null, focus: false, tick: 0 },
    editorFocus: 0,
    inspectorTab: "variables",
    consoleDraft: { text: "", tick: 0 },
    consoleInsert: { text: "", tick: 0 },
    editorJump: null,
  };
}

function checksOf({ current, automatic, off }: AppUpdate): WorkbenchState["updateChecks"] {
  return { current, automatic, off };
}

const STILL_RUNNING = "A command is still running. Restart when it has finished.";
/** Menu items that do nothing behind a dialog: they edit or run what it covers. */
const COVERED_BY_DIALOGS: ReadonlySet<string> = new Set([
  MENU_ACTIONS.fileSave,
  MENU_ACTIONS.editUndo,
  MENU_ACTIONS.editRedo,
  MENU_ACTIONS.runSelection,
  MENU_ACTIONS.runFile,
]);

/**
 * Whether a restart would clear anything: a dataset, results on screen, or what an earlier
 * command left behind (estimates, matrices, globals), which the workbench does not list.
 */
function holdsSession({ meta, history, entries }: WorkbenchState): boolean {
  return history.length > 0 || entries.length > 0 || (meta?.n_vars ?? 0) > 0;
}

function finiteScalar(value: ScalarValue | undefined): number | null {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

function lineStartOffset(doc: string, zeroBasedLine: number): number {
  if (zeroBasedLine <= 0) return 0;
  let offset = 0;
  let line = 0;
  while (line < zeroBasedLine && offset < doc.length) {
    const nl = doc.indexOf("\n", offset);
    if (nl < 0) return doc.length;
    offset = nl + 1;
    line += 1;
  }
  return offset;
}

/**
 * The two sources of an entry's transcript. The same text reaches the workbench twice: piece by
 * piece in `output` events, and whole in the response. They are kept apart and the transcript is
 * derived from both ({@link transcriptOf}), so it reads the same whichever arrives first.
 */
export interface TranscriptParts {
  /** What the `output` events delivered so far, in order. */
  streamed: string;
  /**
   * The response's transcript, once the request was answered. `complete` is false when the
   * server cut it short (`output_truncated`) or the response carries none.
   */
  reply: { output: string; complete: boolean } | null;
}

/**
 * The transcript to show. A complete reply is the whole of it, however much was also streamed.
 * One that is not complete is only a floor: the stream replaces it once it has delivered more.
 */
export function transcriptOf(parts: TranscriptParts): string {
  const { streamed, reply } = parts;
  if (reply === null) return streamed;
  if (reply.complete) return reply.output;
  return streamed.length >= reply.output.length ? streamed : reply.output;
}

/** What to tell the user about a failed request. */
export function describeError(error: unknown): Banner {
  if (error instanceof RpcError) {
    return { tone: "error", message: error.message, rc: error.rc ?? null };
  }
  if (error instanceof TransportError) {
    switch (error.kind) {
      case "unauthenticated":
        return { tone: "error", message: "The session has expired. Sign in again.", rc: null };
      case "forbidden":
        return {
          tone: "error",
          message: "The server refused the request (host or origin not allowed).",
          rc: null,
        };
      case "too_large":
        return { tone: "error", message: "The request is larger than the 1 MiB limit.", rc: null };
      case "closed":
        return { tone: "error", message: "The connection closed before a reply arrived.", rc: null };
      default:
        return { tone: "error", message: error.message || "The server is unreachable.", rc: null };
    }
  }
  return {
    tone: "error",
    message: error instanceof Error ? error.message : String(error),
    rc: null,
  };
}

/**
 * What telemetry says about a failed request: its kind, never its message, which can name the
 * user's files, variables and values.
 */
export function errorTelemetry(error: unknown): TelemetryProps {
  if (error instanceof RpcError) {
    const name = Object.entries(ErrorCodes).find(([, code]) => code === error.code)?.[0];
    return { error_type: "rpc_error", error_category: name?.toLowerCase() ?? "other" };
  }
  if (error instanceof TransportError) {
    return { error_type: "transport_error", error_category: error.kind };
  }
  return { error_type: "client_error", error_category: "other" };
}

function quoteArg(path: string): string {
  return `"${path}"`;
}

/** Whether `session.info` says the session is still executing the request `requestId`. */
function stillRunning(info: Pick<SessionInfo, "busy" | "request_id">, requestId: RpcId): boolean {
  return info.busy && info.request_id === requestId;
}

export class WorkbenchStore {
  readonly client: RustataClient;
  /**
   * Where native menu clicks and keyboard shortcuts meet, so one keystroke runs its action
   * once. The store handles the actions that only touch state; the editor pane and the app
   * handle the rest.
   */
  readonly menuActions: MenuActionDispatcher;
  private state: WorkbenchState;
  /** The theme choice (owned by `useTheme`), once the app has reported it. */
  private menuTheme: ThemeChoice | null = null;
  private reportedMenuState: string | null = null;
  private readonly listeners = new Set<() => void>();
  private readonly pendingOutput = new Map<string, string>();
  /** The transcript sources of the entries that have any, by entry key. */
  private readonly transcripts = new Map<string, TranscriptParts>();
  /** Ids of the requests this client sent with `begin` in this session, oldest first. */
  private readonly ownRequests = new Set<RpcId>();
  private flushScheduled = false;
  private readonly schedule: (flush: () => void) => void;
  private readonly now: () => number;
  private counter = 0;
  private refreshSeq = 0;
  /** The last variable list and the server's name for its content, whatever session it came from. */
  private variableList: { token: string; variables: VariableMeta[] } | null = null;
  private refreshTimer: ReturnType<typeof setTimeout> | null = null;
  /** Counts `cancel` calls, so only the newest one's reply decides what Cancel shows. */
  private cancelSeq = 0;
  /**
   * Settles when the do-file write asked for last is over, however it ended. Writes go out one
   * at a time, in the order they were asked for ({@link writeDo}).
   */
  private lastWrite: Promise<void> = Promise.resolve();
  /** Counts requests to replace the do-file (New, Open); only the newest one is carried out. */
  private docSeq = 0;
  /**
   * Do-files being read to replace the one in the editor. The files of the desktop shell wait
   * for them ({@link freeToOpen}).
   */
  private docReads = 0;
  /** The working directory the file browser last went to. */
  private listedWorking = ".";
  /** Files the desktop shell asked to open, in the order they arrived. */
  private readonly openQueue: OpenFileRequest[] = [];
  private openingQueued = false;
  /** The shell was asked to install the update and restart, and has not refused. */
  private restarting = false;
  private readonly externalProbeMs: number;
  private externalDelay: number;
  private externalTimer: ReturnType<typeof setTimeout> | null = null;
  private readonly unsubscribe: Array<() => void> = [];
  private started = false;

  constructor(
    readonly transport: ProtocolTransport,
    options: StoreOptions = {},
  ) {
    this.client = new RustataClient(transport);
    this.state = initialState(transport);
    this.schedule =
      options.schedule ??
      ((flush) => {
        if (typeof requestAnimationFrame === "function") requestAnimationFrame(() => flush());
        else setTimeout(flush, 16);
      });
    this.now = options.now ?? (() => Date.now());
    this.externalProbeMs = Math.max(1, options.externalProbeMs ?? EXTERNAL_PROBE_MS);
    this.externalDelay = this.externalProbeMs;
    this.menuActions = new MenuActionDispatcher({ now: options.menuClock });
    this.menuActions.on(MENU_ACTIONS.runFile, () => void this.runDocument());
    this.menuActions.on(MENU_ACTIONS.runCancel, () => void this.cancel());
    this.menuActions.on(MENU_ACTIONS.viewValueLabels, ({ checked }) => {
      this.setValueLabels(checked ?? !this.state.valueLabels);
    });
    this.menuActions.on(MENU_ACTIONS.viewEsample, ({ checked }) => {
      const on = checked ?? !this.state.esampleHighlight;
      this.setEsampleHighlight(on);
      // The native item already shows `on`: put it back when there is no sample to highlight.
      if (this.state.esampleHighlight !== on) this.syncMenuState(true);
    });
    this.menuActions.on(QUIT_ACTION, () => void this.quit());
  }

  // --- subscription ---------------------------------------------------------------------------

  getState = (): WorkbenchState => this.state;

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };

  private set(patch: Partial<WorkbenchState>): void {
    this.state = { ...this.state, ...patch };
    this.syncMenuState();
    for (const listener of [...this.listeners]) listener();
  }

  private patchEntry(key: string, patch: Partial<StreamEntry>): void {
    let changed = false;
    const entries = this.state.entries.map((entry) => {
      if (entry.key !== key) return entry;
      changed = true;
      return { ...entry, ...patch };
    });
    if (changed) this.set({ entries });
  }

  private entry(key: string): StreamEntry | undefined {
    return this.state.entries.find((entry) => entry.key === key);
  }

  // --- lifecycle ------------------------------------------------------------------------------

  /** Subscribe to the transport and connect. `token` is a one-time URL bootstrap token. */
  async start(token?: string | null): Promise<void> {
    if (!this.started) {
      this.started = true;
      this.unsubscribe.push(
        this.transport.onStatus((status) => this.onStatus(status)),
        this.transport.onEvent((event) => this.onEvent(event)),
      );
      if (this.transport.onSessionChange) {
        this.unsubscribe.push(
          this.transport.onSessionChange((sessionId) => this.enterSession(sessionId)),
        );
      }
      if (this.transport.onNotice) {
        this.unsubscribe.push(
          this.transport.onNotice((message) =>
            this.set({ banner: { tone: "warning", message, rc: null } }),
          ),
        );
      }
      if (this.transport.onOpenFile) {
        this.unsubscribe.push(this.transport.onOpenFile((file) => this.queueOpenFile(file)));
      }
      if (this.transport.onMenuAction) {
        this.unsubscribe.push(
          this.transport.onMenuAction((event) => {
            if (this.dialogOpen() && COVERED_BY_DIALOGS.has(event.action)) return;
            this.menuActions.dispatch(
              event.action,
              "menu",
              event.checked === undefined ? {} : { checked: event.checked },
            );
          }),
        );
      }
      if (this.transport.onUpdate) {
        this.unsubscribe.push(this.transport.onUpdate((update) => this.onUpdate(update)));
      }
    }
    if (token && this.transport.authenticate) {
      await this.login(token);
      return;
    }
    try {
      await this.transport.connect();
    } catch (error) {
      this.onConnectError(error);
    }
  }

  stop(): void {
    for (const off of this.unsubscribe.splice(0)) off();
    if (this.refreshTimer) clearTimeout(this.refreshTimer);
    if (this.externalTimer) clearTimeout(this.externalTimer);
    this.refreshTimer = null;
    this.externalTimer = null;
    this.openQueue.length = 0;
    this.started = false;
    this.transport.close();
  }

  private onConnectError(error: unknown): void {
    if (error instanceof TransportError && error.kind === "unauthenticated") {
      this.set({ auth: { ...this.state.auth, required: true, pending: false } });
      return;
    }
    this.set({ banner: describeError(error) });
  }

  /** Try to connect again after the transport gave up. */
  async reconnect(): Promise<void> {
    this.set({ banner: null });
    try {
      await this.transport.connect();
    } catch (error) {
      this.onConnectError(error);
    }
  }

  /** Exchange a bearer token for a session cookie and connect. */
  async login(token: string): Promise<boolean> {
    const value = token.trim();
    if (value === "") {
      this.set({ auth: { required: true, pending: false, error: "Enter the session token." } });
      return false;
    }
    if (!this.transport.authenticate) return false;
    this.set({ auth: { required: this.state.auth.required, pending: true, error: null } });
    try {
      await this.transport.authenticate(value);
      this.set({ auth: { required: false, pending: false, error: null }, banner: null });
      return true;
    } catch (error) {
      const message =
        error instanceof TransportError && error.kind === "unauthenticated"
          ? "That token was not accepted. Copy it again from the terminal running rustata serve."
          : describeError(error).message;
      this.set({ auth: { required: true, pending: false, error: message } });
      return false;
    }
  }

  private onStatus(status: ConnectionStatus): void {
    const previous = this.state.connection.state;
    this.set({ connection: status });
    if (status.state === "unauthenticated") {
      this.set({ auth: { ...this.state.auth, required: true, pending: false } });
      return;
    }
    if (status.state === "connected" && previous !== "connected") {
      this.set({ auth: { required: false, pending: false, error: null } });
      void this.onConnected();
      this.openQueuedFiles();
    }
  }

  private async onConnected(): Promise<void> {
    // Commands of other clients that were running when the connection dropped may be over.
    const unfinished = this.externalRunning();
    try {
      const session = await this.client.info();
      this.enterSession(session.session_id, false);
      this.set({ session });
      this.finishExternal(
        (entry) => unfinished.has(entry.key) && !stillRunning(session, entry.requestId),
      );
    } catch (error) {
      this.set({ banner: describeError(error) });
    }
    await Promise.all([this.refresh(), this.listFiles(this.state.files.dir)]);
  }

  /**
   * Note the session the workbench is talking to. When it is not the one before it, what was
   * read from the old session is dropped at once, before anything can be asked of the new one:
   * the dataset description and the rows cached under it (two sessions can report the same
   * schema and the same revisions and still hold different data). The transcript stays; it is
   * a record of what ran, and nothing the new session says is added to it: the new session's
   * requests get entries of their own, also under an id the old one used ({@link keyForRequest}).
   */
  private enterSession(sessionId: unknown, reload = true): void {
    const id = typeof sessionId === "string" ? sessionId : "";
    const previous = this.state.sessionId;
    if (id === previous) return;
    if (previous === null) {
      // An event can beat the session's name (the desktop shell listens before it asks for
      // it): what is in the stream by now ran in this session.
      const { entries } = this.state;
      this.set({
        sessionId: id,
        entries: entries.some((entry) => entry.sessionId === null)
          ? entries.map((entry) => (entry.sessionId === null ? { ...entry, sessionId: id } : entry))
          : entries,
      });
      return;
    }
    // Nothing of the session that is gone is still running.
    this.finishExternal(() => true);
    // Its request ids say nothing in the new one, where any client may use them again.
    this.ownRequests.clear();
    this.refreshSeq += 1;
    this.set({
      sessionId: id,
      session: null,
      inspect: null,
      meta: null,
      metaLoading: false,
      esampleHighlight: false,
      sampleHighlight: "none",
    });
    // The transport announces a session before it reports `connected`, and `onConnected`
    // reloads then. A session swapped under a connection that stayed up is reloaded here.
    if (reload && this.state.connection.state === "connected") void this.onConnected();
  }

  // --- session state --------------------------------------------------------------------------

  /** Reload `session.inspect` and `dataset.meta`. Only the newest refresh is applied. */
  async refresh(): Promise<void> {
    const seq = ++this.refreshSeq;
    this.set({ metaLoading: true });
    try {
      const [inspect, meta] = await Promise.all([this.client.inspect(), this.datasetMeta()]);
      if (seq !== this.refreshSeq) return;
      const prevMeta = this.state.meta;
      const sampleChanged =
        prevMeta !== null &&
        (prevMeta.dataset_revision !== meta.dataset_revision ||
          prevMeta.estimation_generation !== meta.estimation_generation);
      const nextSampleHighlight: SampleHighlight = !meta.has_esample
        ? "none"
        : this.state.sampleHighlight === "dropped" && sampleChanged
          ? "none"
          : this.state.sampleHighlight;
      this.set({
        inspect,
        meta,
        metaLoading: false,
        // Highlighting needs an estimation sample to point at; Dropped clears on revision or estimation change.
        sampleHighlight: nextSampleHighlight,
        esampleHighlight: nextSampleHighlight === "included",
      });
    } catch (error) {
      if (seq !== this.refreshSeq) return;
      this.set({ metaLoading: false });
      if (!(error instanceof TransportError)) this.set({ banner: describeError(error) });
    }
  }

  /**
   * `dataset.meta`. With thousands of variables their list is megabytes, and most commands do not
   * change it: the server then leaves it out, and `variables` is the same array as before.
   */
  private async datasetMeta(): Promise<DatasetMeta> {
    const known = this.variableList;
    const reply = await this.client.datasetMeta({ variables_token: known?.token ?? "" });
    const { variables_token: token, ...meta } = reply;
    if (reply.variables !== null) {
      this.variableList = token === undefined ? null : { token, variables: reply.variables };
      return { ...meta, variables: reply.variables };
    }
    // Only the list that was asked about may be kept. For any other, ask for the whole of it.
    if (known === null || token !== known.token) {
      return (await this.client.datasetMeta()) as DatasetMeta;
    }
    return { ...meta, variables: known.variables };
  }

  private scheduleRefresh(): void {
    if (this.refreshTimer) clearTimeout(this.refreshTimer);
    this.refreshTimer = setTimeout(() => {
      this.refreshTimer = null;
      if (!this.state.running) void this.refresh();
    }, 150);
  }

  // --- events ---------------------------------------------------------------------------------

  /**
   * The entry of the request `requestId` of the session the workbench is in. A request id means
   * something inside one session only: the clients of the next one count from the same ids
   * again. So an entry of a session that is gone is never found, whatever its id.
   */
  private keyForRequest(requestId: RpcId): string | null {
    if (requestId === null || requestId === undefined) return null;
    const { entries, sessionId } = this.state;
    for (let i = entries.length - 1; i >= 0; i -= 1) {
      const entry = entries[i];
      if (entry.requestId === requestId && entry.sessionId === sessionId) return entry.key;
    }
    return null;
  }

  /** This client's running command, unless it was sent to a session that is gone. */
  private runningHere(): WorkbenchState["running"] {
    const { running, sessionId } = this.state;
    return running && this.entry(running.key)?.sessionId === sessionId ? running : null;
  }

  /** The entry an event belongs to; work started by another client gets its own entry. */
  private entryForEvent(event: SessionEvent): string | null {
    const requestId = event.request_id;
    if (requestId === null || requestId === undefined) return null;
    const known = this.keyForRequest(requestId);
    if (known) return known;
    // A late event of one of this client's own commands whose entry is gone (cleared, or
    // pushed out of the stream): there is nothing to add it to, and it is nobody else's.
    if (this.ownRequests.has(requestId)) return null;
    const key = this.nextKey();
    const entry: StreamEntry = {
      key,
      sessionId: this.state.sessionId,
      requestId,
      source: "system",
      code: "(started from another client)",
      status: "running",
      output: "",
      outputTruncated: false,
      rc: null,
      message: null,
      diagnostic: null,
      card: null,
      cardExtras: null,
      plots: [],
      origin: null,
      startedAt: this.now(),
      durationMs: null,
    };
    this.pushEntry(entry);
    return key;
  }

  private onEvent(event: SessionEvent): void {
    // One command runs at a time, in order: an event of another request means every command
    // seen before it is over.
    this.finishExternal((entry) => entry.requestId !== event.request_id);
    this.applyEvent(event);
    this.watchExternal(true);
  }

  private applyEvent(event: SessionEvent): void {
    switch (event.kind) {
      case "output": {
        const key = this.entryForEvent(event);
        if (!key || !event.data.text) return;
        // The reply already put the whole transcript on the entry: this is the same text again.
        if (this.transcripts.get(key)?.reply?.complete) return;
        this.pendingOutput.set(key, (this.pendingOutput.get(key) ?? "") + event.data.text);
        if (!this.flushScheduled) {
          this.flushScheduled = true;
          this.schedule(() => this.flushOutput());
        }
        return;
      }
      case "plot_added": {
        // Work without a request id (a session task) is shown with the command that is running.
        const key =
          event.request_id === null || event.request_id === undefined
            ? (this.runningHere()?.key ?? null)
            : this.entryForEvent(event);
        if (!key) return;
        const entry = this.entry(key);
        if (!entry || entry.plots.some((plot) => plot.id === event.data.plot.id)) return;
        this.patchEntry(key, { plots: [...entry.plots, event.data.plot] });
        return;
      }
      case "state_changed": {
        // Our own commands refresh when they finish; this catches changes made elsewhere.
        const ours = this.runningHere()?.requestId === event.request_id;
        if (!ours) this.scheduleRefresh();
        // The session publishes its changes when the request is over, after everything else.
        this.finishExternal((entry) => entry.requestId === event.request_id);
        return;
      }
      case "cancelled":
      case "error": {
        // An entry of ours is settled by its response; one from another client only by events.
        if (this.ownRequests.has(event.request_id)) return;
        const key = this.keyForRequest(event.request_id);
        const entry = key ? this.entry(key) : undefined;
        if (!key || !entry) return;
        // `ok` without a return code was inferred from the session moving on; this is the fact.
        const open = entry.status === "running" || (entry.status === "ok" && entry.rc === null);
        if (entry.source === "system" && open) {
          this.flushOutput();
          this.patchEntry(key, {
            status: event.kind === "cancelled" ? "cancelled" : "error",
            rc: event.data.rc,
            message: event.data.message,
            diagnostic: event.kind === "error" ? (event.data.diagnostic ?? null) : null,
            durationMs: entry.durationMs ?? this.now() - entry.startedAt,
          });
        }
        return;
      }
    }
  }

  private flushOutput(): void {
    this.flushScheduled = false;
    if (this.pendingOutput.size === 0) return;
    const pending = new Map(this.pendingOutput);
    this.pendingOutput.clear();
    const entries = this.state.entries.map((entry) => {
      const text = pending.get(entry.key);
      if (!text) return entry;
      const parts = this.transcriptParts(entry.key);
      const slack = parts.reply === null ? OUTPUT_SLACK_CHARS : 0;
      parts.streamed = clipOutput(parts.streamed + text, MAX_OUTPUT_CHARS, slack);
      const output = transcriptOf(parts);
      return output === entry.output ? entry : { ...entry, output };
    });
    this.set({ entries });
  }

  /** The transcript sources of the entry `key`, created on first use. */
  private transcriptParts(key: string): TranscriptParts {
    let parts = this.transcripts.get(key);
    if (!parts) {
      parts = { streamed: "", reply: null };
      this.transcripts.set(key, parts);
    }
    return parts;
  }

  /**
   * Record the response's transcript for the entry `key` and return the transcript to show.
   * Text streamed before the response and text streamed after it are both accounted for, so
   * neither order doubles the output.
   */
  private replyTranscript(key: string, output: string, truncated: boolean): string {
    this.flushOutput();
    const parts = this.transcriptParts(key);
    parts.reply = {
      output: clipOutput(output, MAX_OUTPUT_CHARS),
      complete: !truncated && output !== "",
    };
    // A complete reply is all there is to show: the streamed copy is not needed again.
    parts.streamed = parts.reply.complete ? "" : clipOutput(parts.streamed, MAX_OUTPUT_CHARS);
    return transcriptOf(parts);
  }

  // --- commands of other clients --------------------------------------------------------------

  /** The keys of the running entries that are not this client's own command. */
  private externalRunning(): Set<string> {
    const ours = this.state.running?.key;
    const keys = new Set<string>();
    for (const entry of this.state.entries) {
      if (entry.status === "running" && entry.key !== ours) keys.add(entry.key);
    }
    return keys;
  }

  /**
   * Settle the entries of other clients' commands that `finished` says are over. Such a command
   * has no response here and the protocol has no "done" event, so its end is inferred: from the
   * session moving on to another request, from `state_changed`, or from `session.info`. A
   * command that failed or was interrupted says so itself with an `error` / `cancelled` event.
   */
  private finishExternal(finished: (entry: StreamEntry) => boolean): void {
    const ours = this.state.running?.key;
    if (!this.state.entries.some((entry) => entry.status === "running" && entry.key !== ours)) {
      return;
    }
    this.flushOutput();
    const now = this.now();
    let changed = false;
    const entries = this.state.entries.map((entry) => {
      if (entry.status !== "running" || entry.key === ours || !finished(entry)) return entry;
      changed = true;
      return { ...entry, status: "ok" as const, durationMs: now - entry.startedAt };
    });
    if (changed) this.set({ entries });
  }

  /**
   * While another client's command looks unfinished, ask the session now and then whether it
   * is still running: a command that changes nothing and prints its last line ends without any
   * event to say so. `sign` says an event just arrived: the first question waits from then.
   */
  private watchExternal(sign = false): void {
    if (!this.started) return;
    if (sign && this.externalTimer) {
      clearTimeout(this.externalTimer);
      this.externalTimer = null;
      this.externalDelay = this.externalProbeMs;
    }
    if (this.externalTimer || this.externalRunning().size === 0) return;
    this.externalTimer = setTimeout(() => {
      this.externalTimer = null;
      void this.probeExternal();
    }, this.externalDelay);
    this.externalDelay = Math.min(this.externalDelay * 2, EXTERNAL_PROBE_MAX_MS);
  }

  private async probeExternal(): Promise<void> {
    // Only what was unfinished when the question was asked is settled by its answer.
    const unfinished = this.externalRunning();
    if (unfinished.size > 0 && this.state.connection.state === "connected") {
      try {
        const info = await this.client.info();
        this.finishExternal(
          (entry) => unfinished.has(entry.key) && !stillRunning(info, entry.requestId),
        );
      } catch {
        // The next event, or the next connect, settles them.
      }
    }
    if (this.externalRunning().size === 0) this.externalDelay = this.externalProbeMs;
    else this.watchExternal();
  }

  // --- running code ---------------------------------------------------------------------------

  private nextKey(): string {
    this.counter += 1;
    return `e${this.counter}`;
  }

  private pushEntry(entry: StreamEntry): void {
    this.setEntries([...this.state.entries, entry].slice(-MAX_ENTRIES));
  }

  /** Replace the stream, and forget what was only kept for entries that left it. */
  private setEntries(entries: StreamEntry[]): void {
    if (this.transcripts.size > 0 || this.pendingOutput.size > 0) {
      const kept = new Set(entries.map((entry) => entry.key));
      for (const perEntry of [this.transcripts, this.pendingOutput]) {
        for (const key of [...perEntry.keys()]) if (!kept.has(key)) perEntry.delete(key);
      }
    }
    this.set({ entries });
  }

  private canRun(): boolean {
    // The app is about to restart: what ran now would be lost.
    if (this.restartUnderWay()) return false;
    if (this.state.running) {
      this.set({
        banner: {
          tone: "warning",
          message: "A command is still running. Wait for it to finish, or cancel it.",
          rc: null,
        },
      });
      return false;
    }
    if (this.state.connection.state !== "connected") {
      this.set({
        banner: { tone: "error", message: "Not connected to a Rustata session.", rc: null },
      });
      return false;
    }
    return true;
  }

  private begin(code: string, source: RunSource): { key: string; id: RpcId } {
    const key = this.nextKey();
    const id = this.transport.nextId();
    this.ownRequests.add(id);
    if (this.ownRequests.size > MAX_OWN_REQUESTS) {
      for (const oldest of this.ownRequests) {
        this.ownRequests.delete(oldest);
        break;
      }
    }
    this.pushEntry({
      key,
      sessionId: this.state.sessionId,
      requestId: id,
      source,
      code,
      status: "running",
      output: "",
      outputTruncated: false,
      rc: null,
      message: null,
      diagnostic: null,
      card: null,
      cardExtras: null,
      plots: [],
      origin: null,
      startedAt: this.now(),
      durationMs: null,
    });
    this.set({
      running: { key, requestId: id, cancelRequested: false },
      banner: null,
    });
    return { key, id };
  }

  /**
   * Run Stata code. `origin.firstLine` is the editor line the code starts on, used to place an
   * error marker.
   */
  async run(
    code: string,
    source: RunSource,
    origin?: { firstLine: number; selectionOffset?: number },
  ): Promise<void> {
    const text = code.replace(/\s+$/, "");
    if (text.trim() === "" || !this.canRun()) return;
    if (source === "editor") this.set({ diagnostics: [] });
    const docSnapshot = this.state.doc;
    const runOrigin: RunOrigin | null = origin
      ? {
          loadId: docSnapshot.loadId,
          docRevision: this.state.docRevision,
          path: docSnapshot.path,
          code: text,
          firstLine: origin.firstLine,
          selectionOffset:
            origin.selectionOffset ?? lineStartOffset(docSnapshot.text, origin.firstLine),
          locatedLine: null,
          locatedBasis: null,
        }
      : null;
    const { key, id } = this.begin(text, source);
    if (runOrigin) this.patchEntry(key, { origin: runOrigin });
    try {
      const result = await (source === "editor"
        ? this.client.evalSelection(text, { id })
        : this.client.eval(text, { id }));
      await this.settle(key, result, runOrigin);
    } catch (error) {
      this.fail(key, error);
    }
  }

  /** Run a workspace do-file with `session.run_file`. */
  async runFile(path: string): Promise<void> {
    if (!this.canRun()) return;
    this.set({ diagnostics: [] });
    const docSnapshot = this.state.doc;
    const isOpenAtStart = docSnapshot.path === path;
    const runOrigin: RunOrigin | null = isOpenAtStart
      ? {
          loadId: docSnapshot.loadId,
          docRevision: this.state.docRevision,
          path: docSnapshot.path,
          code: docSnapshot.text,
          firstLine: 0,
          selectionOffset: 0,
          locatedLine: null,
          locatedBasis: null,
        }
      : null;
    const { key, id } = this.begin(`do ${quoteArg(path)}`, "file");
    if (runOrigin) this.patchEntry(key, { origin: runOrigin });
    try {
      const result = await this.client.runFile(path, { id });
      const effectiveOrigin =
        runOrigin &&
        this.state.doc.loadId === runOrigin.loadId &&
        this.state.docRevision === runOrigin.docRevision
          ? runOrigin
          : this.state.doc.path === path
            ? {
                loadId: this.state.doc.loadId,
                docRevision: this.state.docRevision,
                path: this.state.doc.path,
                code: this.state.doc.text,
                firstLine: 0,
                selectionOffset: 0,
                locatedLine: null,
                locatedBasis: null,
              }
            : null;
      await this.settle(key, result, effectiveOrigin);
    } catch (error) {
      this.fail(key, error);
    }
  }

  /**
   * Run the editor's file: save it and execute it with `session.run_file`, or evaluate the
   * buffer directly when it has never been saved.
   */
  async runDocument(): Promise<void> {
    const { doc } = this.state;
    if (doc.text.trim() === "") return;
    if (doc.path === null) {
      await this.run(doc.text, "editor", { firstLine: 0 });
      return;
    }
    if (!this.canRun()) return;
    if (doc.text !== doc.savedText && !(await this.saveDoc())) return;
    await this.runFile(doc.path);
  }

  /**
   * Bring into view what `browse`, `edit` and `doedit` asked for. The keyboard follows only from
   * the command line: whoever runs a do-file line by line goes on in the editor.
   */
  private showWindows(windows: readonly WindowRequest[], source: RunSource | undefined): void {
    const focus = source === "console";
    for (const request of windows) {
      if (request.window === "data") {
        const { variable, observation } = request;
        this.set({
          valueLabels: request.value_labels,
          dataFocus: this.state.dataFocus + 1,
          dataView: { variable, observation, focus, tick: this.state.dataView.tick + 1 },
        });
      } else if (request.path === null || request.path === this.state.doc.path) {
        this.set({ editorFocus: this.state.editorFocus + 1 });
      } else {
        const { sessionId } = this.state;
        const outdated = () => this.state.sessionId !== sessionId;
        void this.openDo(request.path, { outdated }).then((opened) => {
          if (opened) this.set({ editorFocus: this.state.editorFocus + 1 });
        });
      }
    }
  }

  private telemetrySurface(): "wasm" | "desktop" | "serve" {
    if (this.transport.kind === "wasm") return "wasm";
    if (this.transport.kind === "tauri") return "desktop";
    return "serve";
  }

  private async settle(key: string, result: ExecResult, origin: RunOrigin | null): Promise<void> {
    const entry = this.entry(key);
    // The response has the whole transcript unless it was truncated; then the stream has more.
    const output = this.replyTranscript(key, result.output, result.output_truncated);
    const status: EntryStatus = result.cancelled ? "cancelled" : result.ok ? "ok" : "error";
    const located =
      origin && result.error && !result.cancelled
        ? locateErrorLine(origin.code, result.error.message, output)
        : null;
    const settledOrigin: RunOrigin | null = origin
      ? {
          ...origin,
          locatedLine: located ? origin.firstLine + located.line : null,
          locatedBasis: located ? located.basis : null,
        }
      : null;
    this.patchEntry(key, {
      status,
      output,
      outputTruncated: result.output_truncated,
      rc: result.rc,
      message: result.error?.message ?? null,
      diagnostic: result.error?.diagnostic ?? null,
      card: result.estimation_card,
      origin: settledOrigin,
      durationMs: result.duration_ms,
    });
    this.remember(key, status, result.rc);
    emitWorkbenchTelemetry("command_executed", this.telemetrySurface(), {
      ...(entry
        ? reportedCommands(entry.code, result.cancelled ? null : result.error)
        : { command_verb: "unknown" }),
      rc: result.rc,
      ok: result.ok,
      cancelled: result.cancelled,
      duration_ms: result.duration_ms,
      source: entry?.source ?? "unknown",
      n_obs_bucket: bucketCount(result.n_obs),
      n_vars_bucket: bucketCount(result.n_vars),
      estimation_changed: result.estimation_changed,
      plots_count: result.plots_added.length,
    });

    if (settledOrigin && result.error && !result.cancelled && located) {
      const docUnchanged =
        this.state.doc.loadId === settledOrigin.loadId &&
        this.state.docRevision === settledOrigin.docRevision;
      const missingVar = docUnchanged
        ? parseVariableNotFound(result.error.rc, result.error.message)
        : null;
      const tokenSpan = missingVar ? findUniqueTokenInCode(settledOrigin.code, missingVar) : null;
      const varNames = this.state.meta?.variables.map((v) => v.name) ?? [];
      const suggestion =
        missingVar && tokenSpan ? findUniqueCloseVariable(missingVar, varNames) : null;
      const diagnostic: EditorDiagnostic = {
        line: settledOrigin.firstLine + located.line,
        rc: result.error.rc,
        message: result.error.message,
      };
      if (tokenSpan && missingVar) {
        diagnostic.from = settledOrigin.selectionOffset + tokenSpan.from;
        diagnostic.to = settledOrigin.selectionOffset + tokenSpan.to;
        diagnostic.missingVar = missingVar;
        if (suggestion) diagnostic.suggestion = suggestion;
      }
      this.set({ diagnostics: [diagnostic] });
    }
    this.endRun(key, true);

    // Plots usually arrive as events first; fetch any the stream did not deliver.
    const have = new Set((this.entry(key)?.plots ?? []).map((plot) => plot.id));
    const missing = result.plots_added.filter((id) => !have.has(id));
    if (missing.length > 0) {
      const fetched = await Promise.all(
        missing.map((id) =>
          this.client.plotsGet(id).then(
            (reply) => reply.plot,
            () => null,
          ),
        ),
      );
      const current = this.entry(key);
      if (current) {
        const byId = new Map<string, PlotSpec>(current.plots.map((plot) => [plot.id, plot]));
        for (const plot of fetched) if (plot) byId.set(plot.id, plot);
        // Keep the order the command drew them in.
        const ordered = result.plots_added
          .map((id) => byId.get(id))
          .filter((plot): plot is PlotSpec => plot !== undefined);
        const extra = current.plots.filter((plot) => !result.plots_added.includes(plot.id));
        this.patchEntry(key, { plots: [...extra, ...ordered] });
      }
    }
    await this.refresh();

    // Re-evaluate r(111) suggestion once refreshed variables arrive (if the diagnostic is still open).
    if (
      settledOrigin &&
      result.error &&
      !result.cancelled &&
      this.state.diagnostics.length === 1 &&
      this.state.diagnostics[0].missingVar &&
      !this.state.diagnostics[0].suggestion
    ) {
      const cur = this.state.diagnostics[0];
      const varNames = this.state.meta?.variables.map((v) => v.name) ?? [];
      const suggestion = findUniqueCloseVariable(cur.missingVar!, varNames);
      if (suggestion) {
        this.set({ diagnostics: [{ ...cur, suggestion }] });
      }
    }

    // The entry is gone when the results were cleared meanwhile. One that started before the first
    // session was known learns its session while it is there; without it, nobody can tell.
    const shown = this.entry(key);
    const ranIn = (shown ?? entry)?.sessionId ?? null;
    const sameSession =
      this.state.sessionId === null ||
      ranIn === this.state.sessionId ||
      (ranIn === null && shown !== undefined);
    if (sameSession) this.showWindows(result.windows, entry?.source);

    // The card has the coefficients; e() has the rest of what a reader wants to see with them.
    const inspect = this.state.inspect;
    if (
      result.estimation_card &&
      inspect &&
      sameSession &&
      inspect.estimation_generation === result.estimation_card.estimation_generation
    ) {
      const macros = inspect.e.macros;
      const scalars = inspect.e.scalars;
      const absorbed = macros.absvars ?? macros.absvar ?? macros.extended_absvars ?? null;
      const clustvar = macros.clustvar ?? null;
      const numSingletons = finiteScalar(scalars.num_singletons);
      const rkf = finiteScalar(scalars.rkf);
      const widstat = finiteScalar(scalars.widstat);
      if (absorbed || clustvar || numSingletons !== null || rkf !== null || widstat !== null) {
        const extras: CardExtras = {
          absorbed: absorbed || null,
          clustvar: clustvar || null,
        };
        if (numSingletons !== null) extras.numSingletons = numSingletons;
        if (rkf !== null) extras.rkf = rkf;
        if (widstat !== null) extras.widstat = widstat;
        this.patchEntry(key, { cardExtras: extras });
      }
    }
  }

  private fail(key: string, error: unknown): void {
    this.flushOutput();
    const banner = describeError(error);
    this.patchEntry(key, {
      status: "error",
      rc: banner.rc,
      message: banner.message,
      diagnostic: null,
      durationMs: this.now() - (this.entry(key)?.startedAt ?? this.now()),
    });
    this.remember(key, "error", banner.rc);
    emitWorkbenchTelemetry("workbench_exception", this.telemetrySurface(), {
      ...errorTelemetry(error),
      rc: banner.rc,
    });
    this.set({ banner });
    this.endRun(key, false);
  }

  /**
   * The command of the entry `key` is over. `answered` says the session replied to it: requests
   * are executed in order, so every command of another client that was already running when
   * this one was sent is over as well. Whatever waited for the session goes next.
   */
  private endRun(key: string, answered: boolean): void {
    const { banner } = this.state;
    this.set({ running: null, banner: banner?.message === STILL_RUNNING ? null : banner });
    if (answered) {
      const { entries } = this.state;
      const index = Math.max(entries.findIndex((entry) => entry.key === key), 0);
      const earlier = new Set(entries.slice(0, index).map((entry) => entry.key));
      this.finishExternal((entry) => earlier.has(entry.key));
    }
    this.openQueuedFiles();
  }

  private remember(key: string, status: EntryStatus, rc: number | null): void {
    const entry = this.entry(key);
    if (!entry) return;
    const history = [
      ...this.state.history,
      { key, code: entry.code, status, rc, at: entry.startedAt },
    ];
    this.set({ history: history.length > MAX_HISTORY ? history.slice(-MAX_HISTORY) : history });
  }

  /**
   * Interrupt the running command. The request is out of band: it never queues behind it.
   *
   * `session.cancel` interrupts what the session is executing at that moment, which need not be
   * this command: it may not have started yet (`requested: false`), or other work may be ahead
   * of it (`request_id` names that request, or is null for a task of the shell itself). Only a
   * reply that names this command leaves Cancel showing "Cancelling"; after any other reply, or
   * none, it can be pressed again.
   */
  async cancel(): Promise<void> {
    const running = this.state.running;
    if (!running) return;
    emitWorkbenchTelemetry("cancel_clicked", this.telemetrySurface(), {});
    this.cancelSeq += 1;
    const attempt = this.cancelSeq;
    this.set({ running: { ...running, cancelRequested: true } });
    let interrupted = false;
    try {
      const reply = await this.client.cancel();
      interrupted = reply.requested === true && reply.request_id === running.requestId;
    } catch (error) {
      this.set({ banner: describeError(error) });
    }
    if (interrupted || attempt !== this.cancelSeq) return;
    const current = this.state.running;
    if (current && current.key === running.key && current.cancelRequested) {
      this.set({ running: { ...current, cancelRequested: false } });
    }
  }

  clearResults(): void {
    const runningKey = this.state.running?.key;
    this.setEntries(this.state.entries.filter((entry) => entry.key === runningKey));
  }

  // --- files ----------------------------------------------------------------------------------

  setFilesOpen(open: boolean): void {
    this.set({ files: { ...this.state.files, open } });
    if (!open) return;
    // The files of a session that can work in any folder are looked for where it works now.
    const working = this.state.inspect?.working_directory;
    const moved = this.reachesEverything && working !== undefined && working !== this.listedWorking;
    if (moved) this.listedWorking = working;
    void this.listFiles(moved ? working : this.state.files.dir);
  }

  /** The desktop app opens every file its user can; the other sessions keep to one folder. */
  get reachesEverything(): boolean {
    return this.transport.kind === "tauri";
  }

  async listFiles(dir: string): Promise<void> {
    this.set({ files: { ...this.state.files, loading: true, error: null } });
    try {
      const list = await this.client.filesList(dir === "." ? undefined : dir);
      this.set({
        files: {
          ...this.state.files,
          dir: list.dir,
          entries: list.entries,
          truncated: list.truncated,
          loading: false,
          error: null,
        },
      });
    } catch (error) {
      this.set({
        files: { ...this.state.files, loading: false, error: describeError(error).message },
      });
    }
  }

  /** Open a workspace entry: descend into a directory, load a do-file, or use a dataset. */
  async openEntry(entry: Pick<FileEntry, "path" | "kind" | "extension">): Promise<void> {
    if (entry.kind === "dir") {
      await this.listFiles(entry.path);
      return;
    }
    const extension = (entry.extension ?? "").toLowerCase();
    if (extension === "dta") {
      await this.openDta(entry.path);
    } else if (extension === "do" || extension === "ado" || extension === "doh") {
      await this.openDo(entry.path);
    } else if (
      extension === "csv" ||
      extension === "tsv" ||
      extension === "xlsx" ||
      extension === "xls"
    ) {
      await this.importWorkspaceData(entry.path);
    } else if (this.transport.downloadFile) {
      await this.downloadWorkspaceFile(entry.path);
    } else {
      this.set({
        banner: {
          tone: "info",
          message: `${entry.path} is not a do-file or a Stata dataset.`,
          rc: null,
        },
      });
    }
  }

  /** Import local browser files into the WASM virtual workspace (`MemoryFs`). */
  async importBrowserFiles(files: FileList | ReadonlyArray<File>): Promise<string[]> {
    if (!this.transport.uploadFiles) return [];
    const items = Array.from(files);
    if (items.length === 0) return [];
    try {
      const payload = await Promise.all(
        items.map(async (file) => ({
          path: file.name,
          bytes: new Uint8Array(await file.arrayBuffer()),
        })),
      );
      const uploaded = await this.transport.uploadFiles(payload);
      await this.listFiles(this.state.files.dir);
      const summary =
        uploaded.length === 1
          ? `Imported ${uploaded[0]} into browser workspace (stays 100% local).`
          : `Imported ${uploaded.length} files into browser workspace (stays 100% local).`;
      this.set({ banner: { tone: "info", message: summary, rc: null } });
      if (uploaded.length === 1) {
        const first = uploaded[0];
        const ext = first.split(".").pop()?.toLowerCase() ?? "";
        if (ext === "do" || ext === "ado" || ext === "doh") {
          await this.openDo(first);
        } else if (ext === "dta" && this.canRun()) {
          await this.openDta(first);
        } else if (
          (ext === "csv" || ext === "tsv" || ext === "xlsx" || ext === "xls") &&
          this.canRun()
        ) {
          await this.importWorkspaceData(first);
        }
      }
      return uploaded;
    } catch (error) {
      this.set({ banner: describeError(error) });
      return [];
    }
  }

  /**
   * Import a workspace-rooted CSV/TSV/Excel dataset directly by literal path (immune to `cd` and
   * Stata command-line quoting) across native `files.import_data` RPC and WASM transport.
   */
  async importWorkspaceData(path: string): Promise<void> {
    if (!this.canRun()) return;
    const ext = path.split(".").pop()?.toLowerCase() ?? "";
    const label =
      ext === "xlsx" || ext === "xls"
        ? `import excel ${quoteArg(path)}, firstrow clear`
        : `import delimited ${quoteArg(path)}, clear`;
    const { key, id } = this.begin(label, "system");
    try {
      const opened = this.transport.importWorkspaceData
        ? await this.transport.importWorkspaceData(path)
        : await this.transport.request<{
            path: string;
            n_obs: number;
            n_vars: number;
          }>("files.import_data", { path }, { id });
      const summary = `(${opened.n_obs.toLocaleString("en-US")} observations, ${opened.n_vars.toLocaleString("en-US")} variables)`;
      this.patchEntry(key, {
        status: "ok",
        rc: 0,
        code:
          ext === "xlsx" || ext === "xls"
            ? `import excel ${quoteArg(opened.path)}, firstrow clear`
            : `import delimited ${quoteArg(opened.path)}, clear`,
        output: summary,
        durationMs: this.now() - (this.entry(key)?.startedAt ?? this.now()),
      });
      this.remember(key, "ok", 0);
      emitWorkbenchTelemetry("dataset_opened", this.telemetrySurface(), {
        // Without an extension, `ext` is the whole path.
        format: ["csv", "tsv", "xlsx", "xls"].includes(ext) ? ext : "other",
        n_obs_bucket: bucketCount(opened.n_obs),
        n_vars_bucket: bucketCount(opened.n_vars),
      });
      this.set({
        files: { ...this.state.files, open: false },
        dataFocus: this.state.dataFocus + 1,
      });
      this.endRun(key, true);
      await this.refresh();
    } catch (error) {
      this.fail(key, error);
    }
  }

  /** Download a file from the WASM virtual workspace to the user's computer. */
  async downloadWorkspaceFile(path: string): Promise<boolean> {
    if (!this.transport.downloadFile) return false;
    try {
      const bytes = await this.transport.downloadFile(path);
      const name = path.split("/").pop() || path;
      const ext = name.split(".").pop()?.toLowerCase() ?? "";
      const mime =
        ext === "svg"
          ? "image/svg+xml"
          : ext === "csv"
            ? "text/csv;charset=utf-8"
            : ext === "do" || ext === "ado" || ext === "txt" || ext === "tex"
              ? "text/plain;charset=utf-8"
              : "application/octet-stream";
      downloadBytes(name, bytes, mime);
      return true;
    } catch (error) {
      this.set({ banner: describeError(error) });
      return false;
    }
  }

  /**
   * Load a workspace do-file into the editor. Unsaved changes are never replaced unasked: the
   * request waits in `discardPrompt` (and this resolves false) until `discard` says to go ahead.
   */
  async openDo(
    path: string,
    options: { discard?: boolean; outdated?: () => boolean } = {},
  ): Promise<boolean> {
    if (!options.discard && this.holdForUnsaved({ kind: "open", path })) return false;
    this.docSeq += 1;
    const seq = this.docSeq;
    // The text that may be replaced: what is in the editor now, saved or given up.
    const replaced = this.state.doc.text;
    this.docReads += 1;
    try {
      const file = await this.client.filesReadDo(path);
      // New, or another Open, was asked for while this file was being read.
      if (seq !== this.docSeq || options.outdated?.()) return false;
      const current = this.state.doc;
      if (current.text !== replaced && current.text !== current.savedText) {
        // Typed while the file was being read: nobody agreed to lose that.
        this.set({ discardPrompt: { next: { kind: "open", path }, saving: false } });
        return false;
      }
      this.set({
        doc: {
          path: file.path,
          text: file.content,
          savedText: file.content,
          loadId: current.loadId + 1,
        },
        docRevision: 0,
        discardPrompt: null,
        diagnostics: [],
        files: { ...this.state.files, open: false },
        banner: file.lossy
          ? {
              tone: "warning",
              message: `${file.path} is not valid UTF-8; some characters were replaced.`,
              rc: null,
            }
          : null,
      });
      return true;
    } catch (error) {
      // Nobody waits for this file any more.
      if (seq !== this.docSeq || options.outdated?.()) return false;
      this.set({ banner: describeError(error) });
      return false;
    } finally {
      // Shown, refused or given up: the files of the desktop shell that waited for it go next.
      this.docReads -= 1;
      this.openQueuedFiles();
    }
  }

  /** Load a dataset with `files.open_dta`; it appears in the stream like any other command. */
  async openDta(path: string): Promise<void> {
    if (!this.canRun()) return;
    const { key, id } = this.begin(`use ${quoteArg(path)}, clear`, "system");
    try {
      const opened = await this.transport.request<{
        path: string;
        n_obs: number;
        n_vars: number;
      }>("files.open_dta", { path }, { id });
      // The reply has no transcript of its own: what was streamed, or a line saying what loaded.
      const streamed = this.replyTranscript(key, "", false);
      const summary = `(${opened.n_obs.toLocaleString("en-US")} observations, ${opened.n_vars.toLocaleString("en-US")} variables)`;
      this.patchEntry(key, {
        status: "ok",
        rc: 0,
        code: `use ${quoteArg(opened.path)}, clear`,
        output: streamed === "" ? summary : streamed,
        durationMs: this.now() - (this.entry(key)?.startedAt ?? this.now()),
      });
      this.remember(key, "ok", 0);
      emitWorkbenchTelemetry("dataset_opened", this.telemetrySurface(), {
        format: "dta",
        n_obs_bucket: bucketCount(opened.n_obs),
        n_vars_bucket: bucketCount(opened.n_vars),
      });
      this.set({
        files: { ...this.state.files, open: false },
        dataFocus: this.state.dataFocus + 1,
      });
      this.endRun(key, true);
      await this.refresh();
    } catch (error) {
      this.fail(key, error);
    }
  }

  /**
   * Start an empty do-file. Unsaved changes are never replaced unasked: the request waits in
   * `discardPrompt` (and this returns false) until `discard` says to go ahead.
   */
  newDoc(options: { discard?: boolean } = {}): boolean {
    if (!options.discard && this.holdForUnsaved({ kind: "new" })) return false;
    this.docSeq += 1;
    this.set({
      doc: { path: null, text: "", savedText: "", loadId: this.state.doc.loadId + 1 },
      docRevision: 0,
      discardPrompt: null,
      diagnostics: [],
    });
    return true;
  }

  setDocText(text: string): void {
    if (text === this.state.doc.text) return;
    this.set({
      doc: { ...this.state.doc, text },
      docRevision: this.state.docRevision + 1,
    });
  }

  /**
   * Save the editor's buffer with `files.write_do`. Needs a path for an unsaved buffer.
   *
   * The reply is about the do-file that was in the editor when the save was asked for, and
   * about the text it had then. It names and cleans that do-file only: one opened or started
   * meanwhile is left alone, and text typed meanwhile stays unsaved.
   *
   * A save waits for the saves asked for before it ({@link writeDo}), so of two saves of one
   * do-file the later one is both what the file holds and what the editor calls saved.
   */
  async saveDoc(path?: string): Promise<boolean> {
    const { loadId, text, path: ownPath } = this.state.doc;
    const target = (path ?? ownPath ?? "").trim();
    if (target === "") {
      this.set({
        banner: { tone: "info", message: "Name the do-file to save it.", rc: null },
      });
      return false;
    }
    try {
      const written = await this.writeDo(target, text);
      const current = this.state.doc;
      // Writes are answered in the order they were asked for: this is the newest answer yet.
      if (current.loadId === loadId) {
        this.set({ doc: { ...current, path: written.path, savedText: text } });
      }
      void this.listFiles(this.state.files.dir);
      return true;
    } catch (error) {
      this.set({ banner: describeError(error) });
      return false;
    }
  }

  /**
   * `files.write_do`, sent once every write asked for before it is over (written or refused).
   *
   * Two writes in flight together can finish in either order, and the file holds whichever
   * finished last, whatever the editor was told. Every do-file write waits in the same line,
   * whatever its path: two spellings can name one file (`analysis`, `analysis.do`).
   */
  private writeDo(path: string, content: string): Promise<WriteResult> {
    const write = this.lastWrite.then(() => this.client.filesWriteDo(path, content));
    this.lastWrite = write.then(
      () => undefined,
      () => undefined,
    );
    return write;
  }

  // --- unsaved changes ------------------------------------------------------------------------

  /**
   * Before `next` replaces the do-file: if it has unsaved changes, ask what to do with them
   * and report that `next` has to wait for the answer.
   */
  private holdForUnsaved(next: DiscardPrompt["next"]): boolean {
    const { doc } = this.state;
    if (doc.text === doc.savedText) return false;
    this.ask(next);
    return true;
  }

  private ask(next: DiscardPrompt["next"]): void {
    // `next` is the newest request now. A do-file still being read for an older one is not
    // shown any more: arriving, it would close this question without an answer.
    this.docSeq += 1;
    this.set({ discardPrompt: { next, saving: false }, settingsOpen: false });
  }

  private carryOn(next: DiscardPrompt["next"], discard: boolean): Promise<boolean> {
    switch (next.kind) {
      case "new":
        return Promise.resolve(this.newDoc({ discard }));
      case "open":
        return this.openDo(next.path, { discard });
      case "restart":
      case "quit":
        // The question named what else is lost: only text typed since is asked about.
        if (!discard && this.holdForUnsaved(next)) return Promise.resolve(false);
        return next.kind === "quit"
          ? this.quit({ discard: true })
          : this.restartToUpdate({ discard: true });
    }
  }

  /** Answer the prompt with "discard": give up the unsaved changes and carry on. */
  async confirmDiscard(): Promise<boolean> {
    const prompt = this.state.discardPrompt;
    if (!prompt || prompt.saving) return false;
    this.set({ discardPrompt: null });
    const done = await this.carryOn(prompt.next, true);
    this.openQueuedFiles();
    return done;
  }

  /** Answer the prompt with "cancel": the do-file stays as it is, unsaved changes included. */
  cancelDiscard(): void {
    if (!this.state.discardPrompt) return;
    this.set({ discardPrompt: null });
    this.openQueuedFiles();
  }

  /**
   * Answer the prompt with "save": write the do-file to its path, then carry on. Nothing is
   * replaced unless the save succeeded; a do-file that was never named cannot be saved here.
   */
  async saveAndContinue(): Promise<boolean> {
    const prompt = this.state.discardPrompt;
    if (!prompt || prompt.saving || this.state.doc.path === null) return false;
    this.set({ discardPrompt: { ...prompt, saving: true } });
    const saved = await this.saveDoc();
    // Cancelled, or asked about something else, while the file was being written.
    if (this.state.discardPrompt?.next !== prompt.next) return false;
    this.set({ discardPrompt: null });
    // Not `discard`: anything that is still unsaved is asked about again.
    const done = saved && (await this.carryOn(prompt.next, false));
    this.openQueuedFiles();
    return done;
  }

  /** End the desktop app, unless that would lose unsaved changes or a run nobody gave up. */
  async quit(options: { discard?: boolean } = {}): Promise<boolean> {
    if (!this.transport.quit) return false;
    if (!options.discard) {
      const next = { kind: "quit" } as const;
      if (this.holdForUnsaved(next)) return false;
      if (this.state.running !== null || this.state.meta?.changed) {
        this.ask(next);
        return false;
      }
    }
    try {
      await this.transport.quit();
      return true;
    } catch (error) {
      this.set({ banner: describeError(error) });
      return false;
    }
  }

  // --- updates of the desktop app ---------------------------------------------------------------

  private onUpdate(update: AppUpdate): void {
    const before = this.state.update?.error ?? null;
    let { banner } = this.state;
    if (update.error !== before) {
      // Trying again: why the last try failed is no longer news.
      if (banner !== null && banner.message === before) banner = null;
      if (update.error !== null) banner = { tone: "error", message: update.error, rc: null };
    }
    this.set({
      update: update.phase === "none" ? null : update,
      updateChecks: checksOf(update),
      banner,
    });
    // Files that were not opened while the update was being installed.
    this.openQueuedFiles();
  }

  /** Download the newer version. A copy that cannot replace itself opens the downloads page. */
  async startUpdate(): Promise<void> {
    const { update } = this.state;
    if (update?.phase !== "available" || !this.transport.startUpdate) return;
    try {
      const now = await this.transport.startUpdate();
      if (now?.phase === "none") {
        const message = `Rustata ${update.version ?? ""} is no longer offered. You can keep using ${update.current}.`;
        this.set({ banner: { tone: "info", message, rc: null } });
      }
    } catch (error) {
      this.set({ banner: { tone: "info", message: describeError(error).message, rc: null } });
    }
  }

  /**
   * Install the downloaded version and restart. A restart clears everything in memory, so it
   * never interrupts a command, and it waits in `discardPrompt` (and this resolves false) until
   * `discard` says to go ahead, unless there is nothing to lose.
   */
  async restartToUpdate(options: { discard?: boolean } = {}): Promise<boolean> {
    if (this.state.update?.phase !== "ready" || !this.transport.restartToUpdate) return false;
    if (this.restarting) return false;
    if (this.state.running !== null) {
      this.set({ banner: { tone: "info", message: STILL_RUNNING, rc: null } });
      return false;
    }
    if (!options.discard) {
      const next = { kind: "restart" } as const;
      if (this.holdForUnsaved(next)) return false;
      if (holdsSession(this.state)) {
        this.ask(next);
        return false;
      }
    }
    this.restarting = true;
    try {
      await this.transport.restartToUpdate();
      return true;
    } catch (error) {
      this.set({ banner: describeError(error) });
      return false;
    } finally {
      this.restarting = false;
      this.openQueuedFiles();
    }
  }

  /** From the click on, before the shell reports that it installs the update. */
  private restartUnderWay(): boolean {
    return this.restarting || this.state.update?.phase === "installing";
  }

  /** Whether something covers the workbench. */
  private dialogOpen(): boolean {
    const { discardPrompt, settingsOpen } = this.state;
    return discardPrompt !== null || settingsOpen || this.restartUnderWay();
  }

  // --- settings of the desktop app --------------------------------------------------------------

  /** Show the settings, unless a question or an installation is in the way. */
  openSettings(): void {
    if (!this.dialogOpen()) this.set({ settingsOpen: true });
  }

  closeSettings(): void {
    this.set({ settingsOpen: false });
  }

  /** Look for a newer version every few hours, or only when asked from the menu. */
  async setAutomaticUpdates(automatic: boolean): Promise<void> {
    try {
      const now = await this.transport.setAutomaticUpdates?.(automatic);
      // Only the setting: a change of the update itself is an event, and may be newer than this.
      if (now) this.set({ updateChecks: checksOf(now) });
    } catch (error) {
      this.set({ banner: describeError(error) });
    }
  }

  // --- files from the desktop shell -----------------------------------------------------------

  /**
   * A file the desktop shell asked to open (a double-clicked file, File > Open, a file handed
   * over at launch). They can arrive faster than the session takes them, and while a command
   * is running, so they wait in line instead of being refused.
   */
  private queueOpenFile(file: OpenFileRequest): void {
    this.openQueue.push(file);
    // The file is what was asked for last, and Settings would hide it.
    this.closeSettings();
    this.openQueuedFiles();
  }

  /** Open the waiting files one after the other, for as long as the workbench is free to. */
  private openQueuedFiles(): void {
    if (this.openingQueued) return;
    this.openingQueued = true;
    void (async () => {
      try {
        while (this.freeToOpen()) {
          const file = this.openQueue.shift();
          if (!file) break;
          await this.openDesktopFile(file);
        }
      } finally {
        this.openingQueued = false;
      }
    })();
  }

  /**
   * Connected, no command of ours running, no question about unsaved changes pending, and no
   * do-file on its way into the editor. A do-file whose question was answered with "discard"
   * is still being read then: the file behind it, taken up now, would ask about text that is
   * already given up, and the do-file arriving would close that question and lose the file.
   */
  private freeToOpen(): boolean {
    const { connection, running, discardPrompt } = this.state;
    return (
      connection.state === "connected" &&
      !this.restartUnderWay() &&
      running === null &&
      discardPrompt === null &&
      this.docReads === 0
    );
  }

  private async openDesktopFile(file: OpenFileRequest): Promise<void> {
    if (file.kind === "dta") await this.openDta(file.path);
    else await this.openDo(file.path);
  }

  // --- native menu ----------------------------------------------------------------------------

  /** The theme choice, for View > Theme. Reporting to the desktop shell starts with this call. */
  setMenuTheme(theme: ThemeChoice): void {
    this.menuTheme = theme;
    this.syncMenuState();
  }

  /**
   * Tell the desktop shell what its menu should show, whenever that changed. A no-op in the
   * browser, where the transport has no menu to report to.
   */
  private syncMenuState(force = false): void {
    if (!this.transport.reportMenuState || this.menuTheme === null) return;
    const next = menuStateOf(this.state, this.menuTheme);
    const key = JSON.stringify(next);
    if (!force && key === this.reportedMenuState) return;
    this.reportedMenuState = key;
    void this.transport.reportMenuState(next);
  }

  // --- view state -----------------------------------------------------------------------------

  setValueLabels(valueLabels: boolean): void {
    this.set({ valueLabels });
  }

  setEsampleHighlight(on: boolean, focus = false): void {
    this.setSampleHighlight(on ? "included" : "none", focus);
  }

  setSampleHighlight(mode: SampleHighlight, focus = false): void {
    const available = this.state.meta?.has_esample ?? false;
    const next: SampleHighlight = available ? mode : "none";
    this.set({
      sampleHighlight: next,
      esampleHighlight: next === "included",
      dataFocus: focus ? this.state.dataFocus + 1 : this.state.dataFocus,
    });
  }

  setInspectorTab(inspectorTab: InspectorTab): void {
    this.set({ inspectorTab });
  }

  /** Put `text` on the command line for editing or re-running (single-click History recall). */
  setConsoleDraft(text: string): void {
    this.set({ consoleDraft: { text, tick: this.state.consoleDraft.tick + 1 } });
  }

  /**
   * Splice `text` at the saved Command caret without executing (Inspector double-click / context
   * menu, typing in the data browser) and give the command line the keyboard.
   */
  insertInConsole(text: string): void {
    this.set({ consoleInsert: { text, tick: this.state.consoleInsert.tick + 1 } });
  }

  /**
   * Jump to and select the unique literal missing variable for an `r(111)` stream entry in the
   * currently open do-file. Returns true if the jump succeeded.
   */
  jumpToEntryError(entryKey: string): boolean {
    const entry = this.entry(entryKey);
    if (!entry || !entry.origin || entry.status !== "error") return false;
    const { doc, docRevision } = this.state;
    if (doc.loadId !== entry.origin.loadId || docRevision !== entry.origin.docRevision) {
      return false;
    }
    const missingVar = parseVariableNotFound(entry.rc, entry.message);
    if (!missingVar) return false;
    const span = findUniqueTokenInCode(entry.origin.code, missingVar);
    if (!span) return false;
    const from = entry.origin.selectionOffset + span.from;
    const to = entry.origin.selectionOffset + span.to;
    const varNames = this.state.meta?.variables.map((v) => v.name) ?? [];
    const suggestion = findUniqueCloseVariable(missingVar, varNames);
    const line = entry.origin.locatedLine ?? entry.origin.firstLine;
    this.set({
      diagnostics: [
        {
          line,
          rc: entry.rc ?? 111,
          message: entry.message ?? `variable ${missingVar} not found`,
          from,
          to,
          missingVar,
          ...(suggestion ? { suggestion } : {}),
        },
      ],
      editorJump: { from, to, tick: (this.state.editorJump?.tick ?? 0) + 1 },
    });
    return true;
  }

  /** Check whether an error entry has a unique, unchanged `r(111)` target in the open do-file. */
  canJumpToEntryError(entry: StreamEntry): boolean {
    if (!entry.origin || entry.status !== "error") return false;
    const { doc, docRevision } = this.state;
    if (doc.loadId !== entry.origin.loadId || docRevision !== entry.origin.docRevision) {
      return false;
    }
    const missingVar = parseVariableNotFound(entry.rc, entry.message);
    if (!missingVar) return false;
    return findUniqueTokenInCode(entry.origin.code, missingVar) !== null;
  }

  setBanner(banner: Banner | null): void {
    this.set({ banner });
  }

  dismissBanner(): void {
    this.set({ banner: null });
  }

  clearDiagnostics(): void {
    if (this.state.diagnostics.length > 0) this.set({ diagnostics: [] });
  }
}
