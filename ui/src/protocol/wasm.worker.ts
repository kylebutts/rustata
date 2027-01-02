/**
 * Dedicated module Web Worker hosting the `crates/rustata-wasm` WebAssembly workbench.
 *
 * The WASM glue (`rustata_wasm.js`) and `.wasm` binary (`rustata_wasm_bg.wasm`) are loaded at
 * runtime from `wasmBaseUrl` via dynamic `import(/* @vite-ignore *\/ ...)`, so normal Vite builds
 * (`rustata-cli serve` and Tauri desktop) do not require pre-built WASM artifacts.
 */

/// <reference lib="webworker" />

interface WasmWorkbenchInstance {
  handle_request(requestJson: string): string;
  upload_file(relPath: string, bytes: Uint8Array): string;
  download_file(relPath: string): Uint8Array;
  delete_file(relPath: string): void;
  list_workspace_files(): string;
  peek_workspace_delta_meta?: () => string;
  take_workspace_delta_meta?: () => string;
  ack_workspace_delta?: (upToRevision: number) => void;
  mark_workspace_clean?: () => void;
  mark_workspace_path_clean?: (relPath: string) => string;
  seed_tutorials(): string;
  export_checkpoint(): string;
  checkpoint_parts(): string[];
  export_checkpoint_part(name: string): Uint8Array;
  restore_checkpoint(
    checkpointJson: string,
    loadPart: (name: string) => Uint8Array | undefined,
    cancelledRequestIdJson?: string,
  ): string;
  import_data_file(relPath: string): string;
}

interface WorkspaceDeltaMetaPayload {
  revision: number;
  upserted: Array<{ path: string; size: number; revision: number }>;
  deleted: string[];
}

export interface RestoredCheckpointSummary {
  dataset_revision: number;
  structural_revision: number;
  n_obs: number;
  n_vars: number;
  cancelled_seq: number | null;
}

/** One dataset of a session snapshot. A name stands for the same bytes for good. */
export interface SessionPart {
  name: string;
  bytes: Uint8Array;
}

/** Everything a new engine needs to continue a session, workspace files aside. */
export interface SessionSnapshot {
  state: string;
  parts: SessionPart[];
}

export type InitStage = "load" | "engine" | "session";

export type WorkerInboundMessage =
  | {
      type: "init";
      wasmBaseUrl: string;
      /** The compiled engine an earlier worker handed over: nothing to download then. */
      engine?: WebAssembly.Module;
      seedTutorials: boolean;
      restoreFiles?: Array<{ path: string; bytes: Uint8Array }>;
      restoreSession?: SessionSnapshot;
      cancelledRequestIdJson?: string;
    }
  | { type: "rpc"; callId: number; requestJson: string }
  | { type: "upload"; callId: number; path: string; bytes: Uint8Array }
  | { type: "download"; callId: number; path: string }
  | { type: "delete"; callId: number; path: string }
  | { type: "list_files"; callId: number }
  /** `haveParts`: the session parts the page holds, which are not sent again. */
  | { type: "snapshot"; callId: number; full?: boolean; haveParts: string[] }
  | { type: "import_data"; callId: number; path: string };

export type WorkerOutboundMessage =
  | {
      type: "ready";
      files: Array<{ path: string; size: number }>;
      restoredSummary?: RestoredCheckpointSummary | null;
    }
  /** The compiled engine, for the page to keep for the next worker. */
  | { type: "engine"; module: WebAssembly.Module }
  /**
   * `load`: a file did not arrive. `engine`: they did, but the engine does not start from them.
   * `session`: the engine works and has the files, but it could not load `restoreSession`.
   */
  | { type: "init_error"; stage: InitStage; message: string; crashed?: boolean }
  | { type: "event"; payload: unknown }
  | { type: "rpc_result"; callId: number; responseJson: string }
  | { type: "upload_result"; callId: number; path: string }
  | { type: "download_result"; callId: number; bytes: Uint8Array }
  | { type: "delete_result"; callId: number; path?: string }
  | { type: "list_files_result"; callId: number; files: Array<{ path: string; size: number }> }
  | {
      type: "snapshot_result";
      callId: number;
      files: Array<{ path: string; bytes: Uint8Array }>;
      deletedPaths?: string[];
      delta?: boolean;
      /** `partNames` lists every part of the session, `parts` the ones the page did not have. */
      session?: SessionSnapshot & { partNames: string[] };
    }
  | { type: "import_data_result"; callId: number; resultJson: string }
  | { type: "error"; callId: number; message: string }
  /** The engine crashed during this call and is gone. */
  | { type: "fatal"; callId: number; message: string };

interface WasmModuleExports {
  default: (moduleOrPath?: unknown) => Promise<unknown>;
  WasmWorkbench: new (onEvent?: (json: string) => void) => WasmWorkbenchInstance;
}

const ctx: DedicatedWorkerGlobalScope = self as unknown as DedicatedWorkerGlobalScope;

let workbench: WasmWorkbenchInstance | null = null;

/**
 * Whether the engine is broken for good, as after running out of memory. Its own errors are strings,
 * and say nothing about it: they can name any file, `out of memory.csv` too.
 */
function isCrash(err: unknown): boolean {
  if (err instanceof WebAssembly.RuntimeError) return true;
  // A full stack leaves the engine in the middle of a call, and it accepts no other after that.
  return (
    err instanceof Error &&
    /recursive use of an object|call stack|too much recursion/i.test(err.message)
  );
}

function post(msg: WorkerOutboundMessage, transfer: Transferable[] = []): void {
  ctx.postMessage(msg, transfer);
}

function formatError(err: unknown): string {
  if (err instanceof Error) return err.message;
  return String(err);
}

/**
 * The session for the page to keep, with the dataset parts it does not have yet. Undefined when
 * the engine cannot export it (no memory left for a copy of the data, say): the files of the same
 * snapshot still count, and the page knows that the session it has is not the current one.
 */
function exportSession(
  engine: WasmWorkbenchInstance,
  haveParts: readonly string[],
  transfer: Transferable[],
): (SessionSnapshot & { partNames: string[] }) | undefined {
  try {
    const state = engine.export_checkpoint();
    const partNames = engine.checkpoint_parts();
    const parts = partNames
      .filter((name) => !haveParts.includes(name))
      .map((name) => ({ name, bytes: engine.export_checkpoint_part(name) }));
    transfer.push(...parts.map((part) => part.bytes.buffer));
    return { state, partNames, parts };
  } catch (err) {
    if (isCrash(err)) throw err;
    return undefined;
  }
}

function normalizeBaseUrl(raw: string): string {
  return raw.endsWith("/") ? raw : `${raw}/`;
}

/** Download and compile the engine, and hand it to the page as well. */
async function loadEngine(url: string): Promise<WebAssembly.Module> {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`HTTP ${response.status}`);
  const streams =
    typeof WebAssembly.compileStreaming === "function" &&
    response.headers.get("Content-Type") === "application/wasm";
  const module = streams
    ? await WebAssembly.compileStreaming(response)
    : await WebAssembly.compile(await response.arrayBuffer());
  try {
    post({ type: "engine", module });
  } catch {
    // This browser cannot pass a module on: the next worker downloads the engine again.
  }
  return module;
}

// A module that does not survive the way here never shows up as a message.
ctx.onmessageerror = () =>
  post({ type: "init_error", stage: "engine", message: "the engine could not be handed over" });

ctx.onmessage = async (event: MessageEvent<WorkerInboundMessage>) => {
  const msg = event.data;
  if (msg.type === "init") {
    let stage: InitStage = "load";
    try {
      const base = normalizeBaseUrl(msg.wasmBaseUrl);
      const jsUrl = `${base}rustata_wasm.js`;
      const [mod, module] = await Promise.all([
        import(/* @vite-ignore */ jsUrl) as Promise<WasmModuleExports>,
        msg.engine ?? loadEngine(`${base}rustata_wasm_bg.wasm`),
      ]);
      stage = "engine";
      await mod.default({ module_or_path: module });
      workbench = new mod.WasmWorkbench((notificationJson: string) => {
        try {
          post({ type: "event", payload: JSON.parse(notificationJson) });
        } catch {
          // Ignore malformed event payloads.
        }
      });
      if (msg.restoreFiles && msg.restoreFiles.length > 0) {
        for (const file of msg.restoreFiles) {
          workbench.upload_file(file.path, file.bytes);
        }
        // Main thread already caches `restoreFiles`; avoid re-transferring them on the next delta.
        workbench.mark_workspace_clean?.();
      } else if (msg.seedTutorials) {
        workbench.seed_tutorials();
      }
      let restoredSummary: RestoredCheckpointSummary | null = null;
      if (msg.restoreSession) {
        stage = "session";
        const { state, parts } = msg.restoreSession;
        const raw = workbench.restore_checkpoint(
          state,
          (name) => parts.find((part) => part.name === name)?.bytes,
          msg.cancelledRequestIdJson,
        );
        restoredSummary = JSON.parse(raw) as RestoredCheckpointSummary;
      }
      const files = JSON.parse(workbench.list_workspace_files()) as Array<{
        path: string;
        size: number;
      }>;
      post({ type: "ready", files, restoredSummary });
    } catch (err) {
      workbench = null;
      // The whole file arrived, and this browser cannot run it.
      if (err instanceof WebAssembly.CompileError) stage = "engine";
      // An engine that gets no memory to start with is as good as crashed.
      const crashed = isCrash(err) || err instanceof RangeError;
      post({ type: "init_error", stage, message: formatError(err), crashed });
    }
    return;
  }

  if (!workbench) {
    post({ type: "error", callId: msg.callId, message: "WASM workbench is not initialized" });
    return;
  }

  try {
    switch (msg.type) {
      case "rpc": {
        const responseJson = workbench.handle_request(msg.requestJson);
        post({ type: "rpc_result", callId: msg.callId, responseJson });
        return;
      }
      case "upload": {
        const path = workbench.upload_file(msg.path, msg.bytes);
        // Host caches uploaded bytes on acknowledgement; mark clean to avoid bouncing large uploads back.
        workbench.mark_workspace_path_clean?.(path);
        post({ type: "upload_result", callId: msg.callId, path });
        return;
      }
      case "download": {
        const bytes = workbench.download_file(msg.path);
        const copy = new Uint8Array(bytes);
        post({ type: "download_result", callId: msg.callId, bytes: copy }, [copy.buffer]);
        return;
      }
      case "delete": {
        workbench.delete_file(msg.path);
        const canonicalPath = workbench.mark_workspace_path_clean?.(msg.path);
        post({ type: "delete_result", callId: msg.callId, path: canonicalPath });
        return;
      }
      case "list_files": {
        const files = JSON.parse(workbench.list_workspace_files()) as Array<{
          path: string;
          size: number;
        }>;
        post({ type: "list_files_result", callId: msg.callId, files });
        return;
      }
      case "snapshot": {
        const files: Array<{ path: string; bytes: Uint8Array }> = [];
        const transfer: Transferable[] = [];
        if (
          !msg.full &&
          typeof workbench.peek_workspace_delta_meta === "function" &&
          typeof workbench.ack_workspace_delta === "function"
        ) {
          const deltaMeta = JSON.parse(
            workbench.peek_workspace_delta_meta(),
          ) as WorkspaceDeltaMetaPayload;
          for (const entry of deltaMeta.upserted) {
            const copy = new Uint8Array(workbench.download_file(entry.path));
            files.push({ path: entry.path, bytes: copy });
            transfer.push(copy.buffer);
          }
          const session = exportSession(workbench, msg.haveParts, transfer);
          post(
            {
              type: "snapshot_result",
              callId: msg.callId,
              files,
              deletedPaths: deltaMeta.deleted,
              delta: true,
              session,
            },
            transfer,
          );
          // Acknowledge ONLY after `postMessage` succeeds so a failed transfer preserves dirty state.
          workbench.ack_workspace_delta(deltaMeta.revision);
          return;
        }
        const entries = JSON.parse(workbench.list_workspace_files()) as Array<{
          path: string;
          size: number;
        }>;
        for (const entry of entries) {
          const copy = new Uint8Array(workbench.download_file(entry.path));
          files.push({ path: entry.path, bytes: copy });
          transfer.push(copy.buffer);
        }
        const session = exportSession(workbench, msg.haveParts, transfer);
        post(
          {
            type: "snapshot_result",
            callId: msg.callId,
            files,
            deletedPaths: [],
            delta: false,
            session,
          },
          transfer,
        );
        workbench.mark_workspace_clean?.();
        return;
      }
      case "import_data": {
        const resultJson = workbench.import_data_file(msg.path);
        post({ type: "import_data_result", callId: msg.callId, resultJson });
        return;
      }
    }
  } catch (err) {
    if (isCrash(err)) {
      workbench = null;
      post({ type: "fatal", callId: msg.callId, message: formatError(err) });
    } else {
      post({ type: "error", callId: msg.callId, message: formatError(err) });
    }
  }
};
