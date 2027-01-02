import { describe, expect, it, vi } from "vitest";

import * as telemetry from "../lib/telemetry";
import { errorTelemetry } from "../state/store";
import { PROTOCOL_VERSION } from "./constants";
import type { SessionEvent } from "./types";
import { WasmWorkerTransport, isWasmRuntime, type WorkerLike } from "./wasmWorker";
import type { InitStage, WorkerInboundMessage, WorkerOutboundMessage } from "./wasm.worker";

let engines = 0;

class FakeWasmWorker implements WorkerLike {
  onmessage: ((event: MessageEvent<WorkerOutboundMessage>) => void) | null = null;
  onerror: ((event: ErrorEvent) => void) | null = null;
  terminated = false;
  readonly received: WorkerInboundMessage[] = [];
  readonly files = new Map<string, Uint8Array>();
  readonly dirty = new Set<string>();
  readonly deleted = new Set<string>();
  useDeltaSnapshots = false;
  snapshotTransferredPaths: string[][] = [];
  holdExec = false;
  /** The data in memory. `/* SET x *\/` in evaluated code changes it. */
  data = "empty";
  /** Like the engine: a new name for every change, never one that another engine used. */
  private readonly engine = ++engines;
  private dataEpoch = 0;
  /** Names of the session parts sent with each snapshot. */
  readonly sentParts: string[][] = [];
  failSessionExport = false;
  trapOnSnapshot = false;
  /** The calls that crash the engine. */
  trapOn: (message: WorkerInboundMessage) => boolean = () => false;
  refuseSession = false;
  /** Do not start: `script` when even the worker itself does not load. */
  failInit: InitStage | "script" | null = null;
  /** That is a crash. */
  failCrashed = false;
  /** Never answer the init message. */
  hangInit = false;
  /** What this worker compiles when it is not given an engine. */
  readonly compiled = { compiled: this } as unknown as WebAssembly.Module;

  private exportSession(haveParts: string[]) {
    if (this.failSessionExport) return undefined;
    const name = `engine${this.engine}/${this.dataEpoch}`;
    const parts = haveParts.includes(name)
      ? []
      : [{ name, bytes: new TextEncoder().encode(this.data) }];
    this.sentParts.push(parts.map((part) => part.name));
    return { state: JSON.stringify({ n_obs: 4, n_vars: 2, part: name }), partNames: [name], parts };
  }

  lastCall(): number {
    const message = this.received.at(-1)!;
    return message.type === "init" ? 0 : message.callId;
  }

  emit(data: WorkerOutboundMessage): void {
    this.onmessage?.({ data } as MessageEvent<WorkerOutboundMessage>);
  }

  postMessage(message: WorkerInboundMessage): void {
    this.received.push(message);
    if (message.type !== "init" && this.trapOn(message)) {
      const { callId } = message;
      queueMicrotask(() => this.emit({ type: "fatal", callId, message: "unreachable" }));
      return;
    }
    if (message.type === "init") {
      if (this.hangInit) return;
      const { failInit } = this;
      if (failInit === "script") {
        queueMicrotask(() => this.onerror?.({} as ErrorEvent));
        return;
      }
      if (failInit) {
        queueMicrotask(() => 
          this.emit({
            type: "init_error",
            stage: failInit,
            message: "HTTP 500",
            crashed: this.failCrashed,
          }),
        );
        return;
      }
      if (!message.engine) {
        queueMicrotask(() => this.emit({ type: "engine", module: this.compiled }));
      }
      if (message.restoreFiles) {
        for (const f of message.restoreFiles) {
          this.files.set(f.path, new Uint8Array(f.bytes));
        }
        this.dirty.clear();
        this.deleted.clear();
      } else if (message.seedTutorials) {
        this.files.set("01_ols_margins.do", new TextEncoder().encode("display 1\n"));
        this.dirty.add("01_ols_margins.do");
      }
      let restoredSummary = null;
      if (message.restoreSession) {
        const { state, parts } = message.restoreSession;
        const parsed = JSON.parse(state) as { n_obs: number; n_vars: number; part: string };
        const bytes = parts.find((part) => part.name === parsed.part)?.bytes;
        if (this.refuseSession || !bytes) {
          queueMicrotask(() =>
            this.emit({ type: "init_error", stage: "session", message: "unreachable" }),
          );
          return;
        }
        this.data = new TextDecoder().decode(bytes);
        restoredSummary = {
          dataset_revision: 3,
          structural_revision: 2,
          n_obs: parsed.n_obs,
          n_vars: parsed.n_vars,
          cancelled_seq: message.cancelledRequestIdJson ? 9 : null,
        };
      }
      queueMicrotask(() => {
        if (restoredSummary?.cancelled_seq && message.cancelledRequestIdJson) {
          this.emit({
            type: "event",
            payload: {
              jsonrpc: "2.0",
              method: "event",
              params: {
                protocol_version: PROTOCOL_VERSION,
                seq: restoredSummary.cancelled_seq,
                request_id: JSON.parse(message.cancelledRequestIdJson),
                kind: "cancelled",
                data: { rc: 1, message: "--Break--" },
              },
            },
          });
        }
        this.emit({
          type: "ready",
          files: [...this.files.entries()].map(([path, b]) => ({ path, size: b.length })),
          restoredSummary,
        });
      });
      return;
    }

    if (message.type === "upload") {
      this.files.set(message.path, new Uint8Array(message.bytes));
      this.dirty.delete(message.path);
      this.deleted.delete(message.path);
      queueMicrotask(() => this.emit({ type: "upload_result", callId: message.callId, path: message.path }));
      return;
    }

    if (message.type === "download") {
      const bytes = this.files.get(message.path);
      queueMicrotask(() => {
        if (!bytes) {
          this.emit({ type: "error", callId: message.callId, message: "not found" });
        } else {
          this.emit({ type: "download_result", callId: message.callId, bytes: new Uint8Array(bytes) });
        }
      });
      return;
    }

    if (message.type === "delete") {
      const canonical = message.path.replace(/^\.\//, "");
      this.files.delete(canonical);
      this.dirty.delete(canonical);
      this.deleted.delete(canonical);
      queueMicrotask(() =>
        this.emit({ type: "delete_result", callId: message.callId, path: canonical }),
      );
      return;
    }

    if (message.type === "list_files") {
      queueMicrotask(() =>
        this.emit({
          type: "list_files_result",
          callId: message.callId,
          files: [...this.files.entries()].map(([path, b]) => ({ path, size: b.length })),
        }),
      );
      return;
    }

    if (message.type === "snapshot") {
      if (this.trapOnSnapshot) {
        queueMicrotask(() =>
          this.emit({ type: "fatal", callId: message.callId, message: "unreachable" }),
        );
        return;
      }
      const session = this.exportSession(message.haveParts);
      if (this.useDeltaSnapshots && !message.full) {
        const upserted = [...this.dirty]
          .filter((p) => this.files.has(p))
          .map((path) => ({ path, bytes: new Uint8Array(this.files.get(path)!) }));
        const deletedPaths = [...this.deleted];
        this.snapshotTransferredPaths.push(upserted.map((f) => f.path));
        this.dirty.clear();
        this.deleted.clear();
        queueMicrotask(() =>
          this.emit({
            type: "snapshot_result",
            callId: message.callId,
            files: upserted,
            deletedPaths,
            delta: true,
            session,
          }),
        );
        return;
      }
      const all = [...this.files.entries()].map(([path, b]) => ({ path, bytes: new Uint8Array(b) }));
      this.snapshotTransferredPaths.push(all.map((f) => f.path));
      this.dirty.clear();
      this.deleted.clear();
      queueMicrotask(() =>
        this.emit({
          type: "snapshot_result",
          callId: message.callId,
          files: all,
          deletedPaths: [],
          delta: false,
          session,
        }),
      );
      return;
    }

    if (message.type === "import_data") {
      queueMicrotask(() =>
        this.emit({
          type: "import_data_result",
          callId: message.callId,
          resultJson: JSON.stringify({
            path: message.path,
            n_obs: 2,
            n_vars: 1,
            dataset_revision: 4,
            structural_revision: 3,
          }),
        }),
      );
      return;
    }

    if (message.type === "rpc") {
      const req = JSON.parse(message.requestJson) as {
        id: string;
        method: string;
        params?: Record<string, unknown>;
      };
      if (req.method === "files.write_do") {
        const raw = String(req.params?.path ?? "");
        const canonical = raw.endsWith(".do") ? raw : `${raw}.do`;
        this.files.set(canonical, new TextEncoder().encode(String(req.params?.content ?? "")));
        queueMicrotask(() =>
          this.emit({
            type: "rpc_result",
            callId: message.callId,
            responseJson: JSON.stringify({
              jsonrpc: "2.0",
              protocol_version: PROTOCOL_VERSION,
              id: req.id,
              result: { path: canonical, bytes: this.files.get(canonical)!.length },
            }),
          }),
        );
        return;
      }
      if (req.method === "files.save_dta") {
        const raw = String(req.params?.path ?? "");
        const canonical = raw.endsWith(".dta") ? raw : `${raw}.dta`;
        this.files.set(canonical, new TextEncoder().encode("DTA-BYTES"));
        queueMicrotask(() =>
          this.emit({
            type: "rpc_result",
            callId: message.callId,
            responseJson: JSON.stringify({
              jsonrpc: "2.0",
              protocol_version: PROTOCOL_VERSION,
              id: req.id,
              result: { path: canonical, bytes: 9 },
            }),
          }),
        );
        return;
      }
      if (req.method === "session.info") {
        queueMicrotask(() =>
          this.emit({
            type: "rpc_result",
            callId: message.callId,
            responseJson: JSON.stringify({
              jsonrpc: "2.0",
              protocol_version: PROTOCOL_VERSION,
              id: req.id,
              result: {
                protocol_version: PROTOCOL_VERSION,
                session_id: "wasm-1",
                workspace: "workspace",
                busy: false,
                request_id: null,
                last_event_seq: 0,
                event_capacity: 1024,
                methods: ["session.eval", "session.info", "files.list"],
              },
            }),
          }),
        );
        return;
      }
      if (req.method === "session.eval") {
        if (this.holdExec) return;
        const code = String(req.params?.code ?? "");
        const set = /SET (\w+)/.exec(code);
        if (set) {
          this.data = set[1];
          this.dataEpoch += 1;
        }
        if (code.includes("WRITE_OUT")) {
          this.files.set("out.csv", new TextEncoder().encode("v\n1\n"));
          this.dirty.add("out.csv");
          this.deleted.delete("out.csv");
        }
        if (code.includes("ERASE_OUT")) {
          this.files.delete("out.csv");
          this.dirty.delete("out.csv");
          this.deleted.add("out.csv");
        }
        queueMicrotask(() => {
          this.emit({
            type: "event",
            payload: {
              jsonrpc: "2.0",
              method: "event",
              params: {
                protocol_version: PROTOCOL_VERSION,
                seq: 1,
                request_id: req.id,
                kind: "output",
                data: { text: "42\n" },
              },
            },
          });
          this.emit({
            type: "rpc_result",
            callId: message.callId,
            responseJson: JSON.stringify({
              jsonrpc: "2.0",
              protocol_version: PROTOCOL_VERSION,
              id: req.id,
              result: {
                rc: 0,
                ok: true,
                cancelled: false,
                output: "42\n",
                output_truncated: false,
                error: null,
                dataset_revision: 1,
                structural_revision: 1,
                n_obs: 0,
                n_vars: 0,
                estimation_changed: false,
                estimation_card: null,
                plots_added: [],
                windows: [],
                duration_ms: 2,
              },
            }),
          });
        });
      }
    }
  }

  terminate(): void {
    this.terminated = true;
  }
}

const REASON = "With large data, that usually means it ran out of memory (it can use 4 GB at most).";
const NOT_BACK =
  "Programs, Mata, constraints and settings such as the seed are not: run those lines again.";
const ADVICE =
  "Try fewer rows or variables, or use the desktop app or the command line, which do not have this limit.";

describe("WasmWorkerTransport", () => {
  it("detects wasm runtime from query param or global flag", () => {
    expect(isWasmRuntime({ location: { search: "?mode=wasm" } })).toBe(true);
    expect(isWasmRuntime({ __RUSTATA_WASM_MODE__: true })).toBe(true);
    expect(isWasmRuntime({ location: { search: "" } })).toBe(false);
  });

  it("connects, streams output events, and round-trips virtual workspace files", async () => {
    const workers: FakeWasmWorker[] = [];
    const transport = new WasmWorkerTransport({
      wasmBaseUrl: "http://localhost/wasm/",
      workerFactory: () => {
        const w = new FakeWasmWorker();
        workers.push(w);
        return w;
      },
    });

    const events: SessionEvent[] = [];
    transport.onEvent((ev) => events.push(ev));

    await transport.connect();
    expect(transport.status).toEqual({ state: "connected", channel: "worker" });
    expect(transport.kind).toBe("wasm");

    const res = await transport.request<{ ok: boolean; output: string }>("session.eval", {
      code: "display 42",
    });
    expect(res.ok).toBe(true);
    expect(res.output).toBe("42\n");
    expect(events.some((ev) => ev.kind === "output")).toBe(true);

    const uploaded = await transport.uploadFiles([
      { path: "custom.csv", bytes: new TextEncoder().encode("x\n1\n2\n") },
    ]);
    expect(uploaded).toEqual(["custom.csv"]);
    const downloaded = await transport.downloadFile("custom.csv");
    expect(new TextDecoder().decode(downloaded)).toBe("x\n1\n2\n");

    transport.close();
    expect(workers[0].terminated).toBe(true);
  });

  it("terminates busy worker on cancel, settles interrupted exec, and restores workspace files", async () => {
    const workers: FakeWasmWorker[] = [];
    const transport = new WasmWorkerTransport({
      wasmBaseUrl: "http://localhost/wasm/",
      workerFactory: () => {
        const w = new FakeWasmWorker();
        workers.push(w);
        return w;
      },
    });

    const sessionChanges = vi.fn();
    const events: SessionEvent[] = [];
    transport.onSessionChange(sessionChanges);
    transport.onEvent((ev) => events.push(ev));

    await transport.connect();
    expect(sessionChanges).toHaveBeenCalledTimes(1);

    await transport.uploadFiles([
      { path: "user_panel.csv", bytes: new TextEncoder().encode("id,y\n1,10\n") },
    ]);

    // Hold the next eval inside worker #1 so it simulates a long synchronous WASM loop.
    workers[0].holdExec = true;
    const evalPromise = transport.request<{ cancelled: boolean; rc: number }>("session.eval", {
      code: "forvalues i = 1/999999 { }",
    });

    const cancelReply = await transport.cancel();
    expect(cancelReply.requested).toBe(true);
    expect(workers[0].terminated).toBe(true);
    expect(workers.length).toBe(2);

    const settled = await evalPromise;
    expect(settled.cancelled).toBe(true);
    expect(settled.rc).toBe(1);
    expect(events.some((ev) => ev.kind === "cancelled")).toBe(true);
    expect(sessionChanges).toHaveBeenCalledTimes(2);
    expect(transport.status).toEqual({ state: "connected", channel: "worker" });

    // Workspace file uploaded before cancel was restored cleanly into worker #2.
    const restored = await transport.downloadFile("user_panel.csv");
    expect(new TextDecoder().decode(restored)).toBe("id,y\n1,10\n");

    // Idle cancel reports requested=false without terminating the worker.
    const idleCancel = await transport.cancel();
    expect(idleCancel).toEqual({ requested: false, request_id: null });
    expect(workers[1].terminated).toBe(false);

    transport.close();
  });

  it("preserves canonical write_do/save_dta paths and session checkpoint across cancel and supports workspace-rooted import", async () => {
    const workers: FakeWasmWorker[] = [];
    const transport = new WasmWorkerTransport({
      wasmBaseUrl: "http://localhost/wasm/",
      workerFactory: () => {
        const w = new FakeWasmWorker();
        workers.push(w);
        return w;
      },
    });
    await transport.connect();

    await transport.request("files.write_do", { path: "analysis", content: "display 1\n" });
    await transport.request("files.save_dta", { path: "analysis", replace: true });
    await transport.request("session.eval", { code: "display 42" });

    workers[0].holdExec = true;
    const evalPromise = transport.request<{ cancelled: boolean; n_obs: number; n_vars: number }>(
      "session.eval",
      { code: "mata: while (1) {}" },
    );
    await transport.cancel();
    const settled = await evalPromise;
    expect(settled.cancelled).toBe(true);
    expect(settled.n_obs).toBe(4);
    expect(settled.n_vars).toBe(2);

    // Both canonical `.do` and `.dta` survived cancel without extension loss!
    expect(new TextDecoder().decode(await transport.downloadFile("analysis.do"))).toBe("display 1\n");
    expect(new TextDecoder().decode(await transport.downloadFile("analysis.dta"))).toBe("DTA-BYTES");

    const imported = await transport.importWorkspaceData("root_data.csv");
    expect(imported.path).toBe("root_data.csv");
    expect(imported.n_obs).toBe(2);

    transport.close();
  });

  it("never leaves execution promise dangling when worker respawn fails during cancel", async () => {
    const { transport, workers, run } = await connected((worker, nth) => {
      if (nth === 2) worker.failInit = "load";
    }, { status: 401 });
    workers[0].holdExec = true;
    const evalPromise = run("sleep 30000");
    await expect(transport.cancel()).rejects.toThrow(/no longer signed in/);
    await expect(evalPromise).rejects.toThrow(/no longer signed in/);
    expect(transport.status.state).toBe("error");
    transport.close();
  });

  it("applies delta snapshots without re-transferring unchanged large uploads and propagates deletions", async () => {
    const workers: FakeWasmWorker[] = [];
    const transport = new WasmWorkerTransport({
      wasmBaseUrl: "http://localhost/wasm/",
      workerFactory: () => {
        const w = new FakeWasmWorker();
        w.useDeltaSnapshots = true;
        workers.push(w);
        return w;
      },
    });
    await transport.connect();

    // Upload a large file; host caches it and worker marks it clean.
    const bigPayload = new Uint8Array(16_384).fill(65);
    await transport.uploadFiles([{ path: "big_panel.dta", bytes: bigPayload }]);

    // Run eval that creates out.csv without modifying big_panel.dta.
    await transport.request("session.eval", { code: "/* WRITE_OUT */ display 1" });
    expect(workers[0].snapshotTransferredPaths.at(-1)).toEqual(["out.csv"]);

    // Run eval that erases out.csv; delta reports deletion and never re-transfers big_panel.dta.
    await transport.request("session.eval", { code: "/* ERASE_OUT */ display 2" });
    expect(workers[0].snapshotTransferredPaths.at(-1)).toEqual([]);

    // Cancel-restart must restore big_panel.dta and NOT resurrect deleted out.csv!
    workers[0].holdExec = true;
    const p = transport.request("session.eval", { code: "sleep 1000" });
    await transport.cancel();
    await p;

    expect((await transport.downloadFile("big_panel.dta")).length).toBe(16_384);
    await expect(transport.downloadFile("out.csv")).rejects.toThrow(/not found/);

    // Canonical delete removes non-normalized paths from cache cleanly.
    await transport.deleteFile("./big_panel.dta");
    workers[1].holdExec = true;
    const p2 = transport.request("session.eval", { code: "sleep 1000" });
    await transport.cancel();
    await p2;
    await expect(transport.downloadFile("big_panel.dta")).rejects.toThrow(/not found/);

    transport.close();
  });

  it("retains pending dirty files when a snapshot delivery fails before acknowledgment", async () => {
    let failFirstSnapshot = true;
    const workers: FakeWasmWorker[] = [];
    const transport = new WasmWorkerTransport({
      wasmBaseUrl: "http://localhost/wasm/",
      workerFactory: () => {
        const w = new FakeWasmWorker();
        w.useDeltaSnapshots = true;
        const origPost = w.postMessage.bind(w);
        w.postMessage = (msg) => {
          if (msg.type === "snapshot" && failFirstSnapshot && w.dirty.has("out.csv")) {
            failFirstSnapshot = false;
            // Simulate a postMessage transfer failure before acknowledgment (dirty stays intact).
            queueMicrotask(() =>
              w.emit({ type: "error", callId: msg.callId, message: "DataCloneError" }),
            );
            return;
          }
          origPost(msg);
        };
        workers.push(w);
        return w;
      },
    });
    await transport.connect();

    // First eval writes out.csv, but its snapshot delivery fails; out.csv must remain dirty!
    await transport.request("session.eval", { code: "/* WRITE_OUT */ display 1" });
    expect(workers[0].dirty.has("out.csv")).toBe(true);

    // Next eval triggers a fresh snapshot which retries and delivers out.csv!
    await transport.request("session.eval", { code: "display 2" });
    expect(workers[0].snapshotTransferredPaths.at(-1)).toEqual(["out.csv"]);
    expect(workers[0].dirty.has("out.csv")).toBe(false);

    transport.close();
  });

  /** A connected transport, the workers it started, and what it told the user. */
  async function connected(
    prepare: (worker: FakeWasmWorker, nth: number) => void = () => {},
    server: { status: number } = { status: 200 },
  ) {
    const started = create(prepare, server);
    await started.transport.connect();
    return started;
  }

  /** `server.status` is what it answers when asked for one of the engine's files. */
  function create(
    prepare: (worker: FakeWasmWorker, nth: number) => void = () => {},
    server: { status: number } = { status: 200 },
  ) {
    const workers: FakeWasmWorker[] = [];
    const notices: string[] = [];
    const statuses: string[] = [];
    const transport = new WasmWorkerTransport({
      wasmBaseUrl: "http://localhost/wasm/",
      retryDelaysMs: [1, 2, 3],
      fetch: async () => ({ status: server.status }) as Response,
      workerFactory: () => {
        const worker = new FakeWasmWorker();
        worker.useDeltaSnapshots = true;
        workers.push(worker);
        prepare(worker, workers.length);
        return worker;
      },
    });
    transport.onNotice((message) => notices.push(message));
    transport.onStatus(({ state, attempt }) => statuses.push(attempt ? `${state} ${attempt}` : state));
    const run = (code: string) => transport.request<{ rc: number }>("session.eval", { code });
    const interrupt = async () => {
      workers.at(-1)!.holdExec = true;
      const busy = run("sleep 1000");
      await transport.cancel();
      return busy;
    };
    return { transport, workers, notices, statuses, run, interrupt };
  }

  it("sends the data once per change and restores the newest copy", async () => {
    const { transport, workers, notices, run, interrupt } = await connected();
    await run("SET one");
    await run("display 1");
    await run("display 2");
    await run("SET two");
    await run("display 3");
    // The first entry is the empty session at the start.
    expect(workers[0].sentParts.map((names) => names.length)).toEqual([1, 1, 0, 0, 1, 0]);

    await interrupt();
    expect(workers[1].data).toBe("two");
    // Again before any command: the page still has its own copy, whatever it handed over.
    await interrupt();
    expect(workers[2].data).toBe("two");
    // A new engine numbers its data from the start. Its first copy must not be taken for an old one.
    await run("SET three");
    await interrupt();
    expect(workers[3].data).toBe("three");
    expect(notices).toEqual([]);
    transport.close();
  });

  it("says how many commands are undone when their copy could not be made", async () => {
    const { transport, workers, notices, run, interrupt } = await connected();
    await run("SET one");
    workers[0].failSessionExport = true;
    await run("/* WRITE_OUT SET two */");
    const notKept =
      "The browser could not back up your session after the last command. " +
      "If you cancel a command now, everything since the last backup is undone. " +
      "Save your data to keep it.";
    expect(notices).toEqual([notKept]);
    // Once is enough.
    await run("SET three");
    expect(notices).toHaveLength(1);
    await interrupt();
    expect(workers[1].data).toBe("one");
    expect(notices.slice(1)).toEqual([
      "The browser engine restarted and your last 2 commands are undone. Run them again.",
    ]);
    // The files of a snapshot count even when the session of it is missing.
    expect(new TextDecoder().decode(await transport.downloadFile("out.csv"))).toBe("v\n1\n");
    // Nothing is undone a second time.
    await run("SET four");
    await interrupt();
    expect(workers[2].data).toBe("four");
    expect(notices).toHaveLength(2);
    // The next time it is news again, until a copy succeeds.
    workers[2].failSessionExport = true;
    await run("SET five");
    workers[2].failSessionExport = false;
    await run("SET six");
    workers[2].failSessionExport = true;
    await run("SET seven");
    expect(notices.slice(2)).toEqual([notKept, notKept]);
    transport.close();
  });

  it("says so when the engine dies while the page copies the session", async () => {
    const { transport, workers, notices, run } = await connected();
    const sessions: string[] = [];
    transport.onSessionChange((id) => sessions.push(id));
    await run("SET one");
    workers[0].trapOnSnapshot = true;
    expect((await run("SET two")).rc).toBe(0);
    await vi.waitFor(() => expect(transport.status.state).toBe("connected"));
    expect(workers[0].terminated).toBe(true);
    expect(workers[1].data).toBe("one");
    expect(notices).toEqual([
      "The browser engine stopped after your last command, while the page was copying the session. " +
        `${REASON} Your data, results and files are back as they were before your last command. ` +
        `${NOT_BACK} ${ADVICE}`,
    ]);
    // Revisions repeat with other data after a step back, so nothing cached may survive it.
    expect(sessions).toEqual(["wasm-1-gen-2"]);
    transport.close();
  });

  it("goes on with an empty engine and says the data is gone when the session cannot be loaded", async () => {
    const { transport, workers, notices, run, interrupt } = await connected((worker, nth) => {
      worker.refuseSession = nth === 2;
    });
    const events: SessionEvent[] = [];
    transport.onEvent((event) => events.push(event));
    await run("/* WRITE_OUT SET one */");
    expect((await interrupt()).rc).toBe(1);
    expect(workers).toHaveLength(3);
    expect(workers[1].terminated).toBe(true);
    expect(workers[2].data).toBe("empty");
    expect(transport.status).toEqual({ state: "connected", channel: "worker" });
    expect(notices).toEqual([expect.stringMatching(/could not bring back your data/)]);
    expect((await transport.downloadFile("out.csv")).length).toBeGreaterThan(0);
    // The empty engine counts its events from 1 again, and they still arrive.
    const before = events.length;
    await run("display 42");
    expect(events.slice(before).map((event) => event.kind)).toEqual(["output"]);
    transport.close();
  });

  const engineOf = (worker: FakeWasmWorker) => {
    const [init] = worker.received;
    return init.type === "init" ? init.engine : undefined;
  };

  it("downloads and compiles the engine once, however often it restarts", async () => {
    const { transport, workers, interrupt } = await connected();
    expect(engineOf(workers[0])).toBeUndefined();
    await interrupt();
    await interrupt();
    expect(workers).toHaveLength(3);
    expect(engineOf(workers[1])).toBe(workers[0].compiled);
    expect(engineOf(workers[2])).toBe(workers[0].compiled);
    transport.close();
  });

  it("falls back to a new download when the browser cannot post the engine", async () => {
    const { transport, workers, run, interrupt } = await connected((worker, nth) => {
      if (nth !== 2) return;
      const accept = worker.postMessage.bind(worker);
      worker.postMessage = (message) => {
        if (message.type === "init" && message.engine) throw new Error("DataCloneError");
        accept(message);
      };
    });
    await run("SET one");
    expect((await interrupt()).rc).toBe(1);
    expect(workers).toHaveLength(2);
    expect(engineOf(workers[1])).toBeUndefined();
    expect(workers[1].data).toBe("one");
    transport.close();
  });

  it("does not try the same engine again after it failed to start", async () => {
    const { transport, workers, run, interrupt } = await connected((worker, nth) => {
      if (nth === 2) worker.failInit = "engine";
      if (nth === 4) worker.failInit = "load";
    });
    await run("SET one");
    await interrupt();
    expect(engineOf(workers[1])).toBe(workers[0].compiled);
    expect(engineOf(workers[2])).toBeUndefined();
    // A script that did not arrive says nothing about the engine.
    await interrupt();
    expect(engineOf(workers[3])).toBe(workers[2].compiled);
    expect(engineOf(workers[4])).toBe(workers[2].compiled);
    expect(workers[4].data).toBe("one");
    transport.close();
  });

  it("tries a few times when the engine does not load, then waits for the user", async () => {
    let online = false;
    const { transport, workers, statuses, run } = create((worker, nth) => {
      if (!online) worker.failInit = nth % 2 ? "load" : "script";
    });
    await expect(transport.connect()).rejects.toThrow(
      "The browser engine could not be loaded. Check your connection, then choose Try again.",
    );
    expect(workers).toHaveLength(4);
    expect(workers.every((worker) => worker.terminated)).toBe(true);
    expect(statuses).toEqual([
      "connecting",
      "reconnecting 1",
      "reconnecting 2",
      "reconnecting 3",
      "error",
    ]);
    online = true;
    await transport.connect();
    expect(transport.status.state).toBe("connected");
    // The first start that works is the first start: with the tutorials.
    expect((await transport.listWorkspaceFiles()).map((file) => file.path)).toEqual([
      "01_ols_margins.do",
    ]);
    expect((await run("display 1")).rc).toBe(0);
    expect(workers).toHaveLength(5);
    transport.close();
  });

  it("does not download an engine again that this browser cannot run", async () => {
    const { transport, workers } = create((worker) => {
      worker.failInit = "engine";
    });
    await expect(transport.connect()).rejects.toThrow(
      "The browser engine does not start in this browser (HTTP 500).",
    );
    expect(workers).toHaveLength(1);
    transport.close();
  });

  it("does not repeat a request the server refuses", async () => {
    for (const status of [401, 403]) {
      const { transport, workers } = create((worker) => {
        worker.failInit = "script";
      }, { status });
      await expect(transport.connect()).rejects.toThrow(/Sign in again in another tab/);
      expect(workers).toHaveLength(1);
      expect(transport.status.state).toBe("error");
      transport.close();
    }
  });

  it("keeps data and files through a restart that fails, for the next attempt", async () => {
    let online = true;
    const { transport, workers, notices, run } = await connected((worker) => {
      if (!online) worker.failInit = "load";
    });
    await run("/* WRITE_OUT SET one */");
    online = false;
    workers[0].holdExec = true;
    const busy = run("sleep 1000");
    busy.catch(() => {});
    await expect(transport.cancel()).rejects.toThrow(/still in this tab: do not close or reload/);
    await expect(busy).rejects.toThrow(/still in this tab/);
    expect(transport.status.state).toBe("error");

    online = true;
    await transport.connect();
    expect(workers.at(-1)!.data).toBe("one");
    expect(new TextDecoder().decode(await transport.downloadFile("out.csv"))).toBe("v\n1\n");

    // The same when the engine died by itself.
    online = false;
    workers.at(-1)!.trapOnSnapshot = true;
    await run("SET two");
    await vi.waitFor(() => expect(transport.status.state).toBe("error"));
    expect(transport.status.detail).toMatch(/still in this tab/);
    online = true;
    await transport.connect();
    expect(workers.at(-1)!.data).toBe("one");
    expect(notices).toEqual([expect.stringMatching(/your last command is undone/)]);
    transport.close();
  });

  it("starts one engine, whoever waits for it", async () => {
    const { transport, workers, run } = await connected((worker, nth) => {
      if (nth === 2 || nth === 3) worker.failInit = "load";
    });
    await run("SET one");
    workers[0].holdExec = true;
    const busy = run("sleep 1000");
    const cancelled = transport.cancel();
    // Twice more in a hurry, and other parts of the page that need an engine meanwhile.
    const again = await Promise.all([transport.cancel(), transport.cancel()]);
    const [files, reply] = await Promise.all([
      transport.listWorkspaceFiles(),
      run("display 1"),
      transport.connect(),
    ]);
    expect(again).toEqual([
      { requested: false, request_id: null },
      { requested: false, request_id: null },
    ]);
    expect(files.length).toBeGreaterThan(0);
    expect(reply.rc).toBe(0);
    expect((await cancelled).requested).toBe(true);
    expect((await busy).rc).toBe(1);
    expect(workers).toHaveLength(4);
    expect(workers.filter((worker) => !worker.terminated)).toHaveLength(1);
    transport.close();
  });

  it("stops at once when it is closed, while an engine starts or between two attempts", async () => {
    for (const failInit of [null, "load"] as const) {
      const { transport, workers, statuses } = create((worker) => {
        worker.failInit = failInit;
        worker.hangInit = failInit === null;
      });
      const start = transport.connect();
      if (failInit) {
        await new Promise<void>((resolve) => {
          transport.onStatus(({ state }) => {
            if (state === "reconnecting") resolve();
          });
        });
      }
      transport.close();
      await expect(start).rejects.toMatchObject({ kind: "closed" });
      await new Promise((resolve) => setTimeout(resolve, 20));
      expect(workers).toHaveLength(1);
      expect(workers[0].terminated).toBe(true);
      expect(statuses.at(-1)).toBe("closed");
    }
  });

  it("goes on after the worker itself crashed", async () => {
    const { transport, workers, notices, run } = await connected();
    await run("SET one");
    workers[0].onerror?.({ message: "worker crashed" } as ErrorEvent);
    expect(workers[0].terminated).toBe(true);
    await vi.waitFor(() => expect(transport.status.state).toBe("connected"));
    expect(workers[1].data).toBe("one");
    expect(notices).toEqual([
      `The browser engine stopped. ${REASON} Your data, results and files are back. ${NOT_BACK} ${ADVICE}`,
    ]);
    // The same in the middle of a command. An error event need not have a message.
    workers[1].holdExec = true;
    const busy = run("sleep 1000");
    workers[1].onerror?.({} as ErrorEvent);
    await expect(busy).rejects.toThrow(/^The browser engine stopped while running this command\./);
    transport.close();
  });

  const runs = (code: string) => (message: WorkerInboundMessage) =>
    message.type === "rpc" && message.requestJson.includes(code);

  it("says what a crash undid, and goes on", async () => {
    const { transport, workers, notices, statuses, run } = await connected((worker) => {
      worker.trapOn = runs("margins");
    });
    await run("/* WRITE_OUT SET one */");
    const events: SessionEvent[] = [];
    transport.onEvent((event) => events.push(event));
    await expect(run("margins treat")).rejects.toMatchObject({
      kind: "engine_crash",
      message:
        `The browser engine stopped while running this command. ${REASON} Your data, results ` +
        `and files are back as they were before the command. ${NOT_BACK} ${ADVICE}`,
    });
    // Said once, when the next command can run.
    expect(transport.status.state).toBe("connected");
    expect(workers[1].data).toBe("one");
    expect(statuses).toEqual(["connecting", "connected", "reconnecting", "connected"]);
    expect(notices).toEqual([]);
    expect((await run("display 1")).rc).toBe(0);
    // The new engine uses numbers of events again, and its events still arrive.
    expect(events.map((event) => event.kind)).toEqual(["output"]);
    expect((await transport.downloadFile("out.csv")).length).toBeGreaterThan(0);

    // Commands that no copy has are undone as well.
    workers[1].failSessionExport = true;
    await run("SET two");
    await expect(run("margins treat")).rejects.toThrow(
      /are back as they were before your last 2 commands\./,
    );
    transport.close();
  });

  it("names a crash during an import and an upload", async () => {
    const { transport, workers, notices } = await connected((worker, nth) => {
      if (nth === 1) worker.trapOn = (message) => message.type === "import_data";
      if (nth === 2) worker.trapOn = (message) => message.type === "upload";
    });
    await expect(transport.importWorkspaceData("big.csv")).rejects.toThrow(
      /stopped while running this command\..* as they were before the command\./,
    );
    const upload = transport.uploadFiles([{ path: "big.csv", bytes: new Uint8Array(3) }]);
    await expect(upload).rejects.toThrow(
      /stopped while importing a file\..* Your data, results and files are back\./,
    );
    expect(workers).toHaveLength(3);
    // The workbench shows both itself.
    expect(notices).toEqual([]);
    transport.close();
  });

  it("says that the data is gone after a second crash, while the session is restored", async () => {
    const { transport, workers, notices, run } = await connected((worker, nth) => {
      worker.trapOn = runs("margins");
      worker.refuseSession = nth === 2;
    });
    await run("SET one");
    await expect(run("margins treat")).rejects.toMatchObject({
      message:
        `The browser engine stopped while running this command. ${REASON} It could not bring back ` +
        `your data and results. Your files are still in the workspace. ${ADVICE}`,
    });
    expect(workers[2].data).toBe("empty");
    expect(notices).toEqual([]);
    transport.close();
  });

  it("keeps everything when no engine starts after a crash", async () => {
    const { transport, workers, notices, run } = await connected((worker, nth) => {
      worker.trapOn = runs("margins");
      // No room for the data, and then not even for the files.
      if (nth === 2) worker.refuseSession = true;
      if (nth === 3) {
        worker.postMessage = () =>
          queueMicrotask(() =>
            worker.emit({
              type: "init_error",
              stage: "engine",
              message: "unreachable",
              crashed: true,
            }),
          );
      }
      // The page itself has no memory for another copy.
      if (nth === 4) {
        worker.postMessage = () => {
          throw new RangeError("Array buffer allocation failed");
        };
      }
    });
    await run("SET one");
    const detail =
      "The browser engine could not start again, most likely because there is not enough memory. " +
      "Close other tabs, then choose Try again. Your data and files are still in this tab: do not close or reload it.";
    await expect(run("margins treat")).rejects.toMatchObject({
      message: `The browser engine stopped while running this command. ${REASON} ${detail}`,
    });
    expect(transport.status).toEqual({ state: "error", detail });
    await expect(transport.connect()).rejects.toThrow(detail);
    await transport.connect();
    expect(workers.at(-1)!.data).toBe("one");
    expect(notices).toEqual([]);
    transport.close();
  });

  it("says so without any data when the engine crashes at its first start", async () => {
    for (const where of ["init", "snapshot", "session.info"]) {
      const { transport, workers, notices } = create((worker, nth) => {
        if (nth > 1) return;
        if (where === "init") worker.failInit = "engine";
        worker.failCrashed = true;
        worker.trapOn = (message) =>
          message.type === where || (message.type === "rpc" && runs(where)(message));
      });
      const start = transport.connect();
      await expect(start, where).rejects.toThrow(/^The browser engine could not start( again)?, most likely/);
      expect(transport.status.state).toBe("error");
      expect(workers).toHaveLength(1);
      expect(workers[0].terminated).toBe(true);
      await transport.connect();
      expect(transport.status.state).toBe("connected");
      expect(workers).toHaveLength(2);
      expect(notices).toEqual([]);
      transport.close();
    }
  });

  it("keeps the data without any files when no engine starts after a crash", async () => {
    const { transport, workers, run } = await connected((worker, nth) => {
      worker.trapOn = runs("margins");
      if (nth === 2) worker.refuseSession = true;
      if (nth === 3) {
        worker.failInit = "engine";
        worker.failCrashed = true;
      }
    });
    await transport.deleteFile("01_ols_margins.do");
    await run("SET one");
    await expect(run("margins treat")).rejects.toThrow(/Your data and files are still in this tab/);
    await transport.connect();
    expect(workers.at(-1)!.data).toBe("one");
    transport.close();
  });

  it("does not listen to a worker that it stopped", async () => {
    const report = vi.spyOn(telemetry, "emitWorkbenchTelemetry");
    const { transport, workers, notices, run, interrupt } = await connected();
    await interrupt();
    workers[1].holdExec = true;
    const busy = run("sleep 1000");
    workers[0].onerror?.({} as ErrorEvent);
    expect(workers[1].terminated).toBe(false);
    // An engine that crashes, and then its worker as well.
    workers[1].emit({ type: "fatal", callId: workers[1].lastCall(), message: "unreachable" });
    workers[1].onerror?.({} as ErrorEvent);
    await expect(busy).rejects.toMatchObject({ kind: "engine_crash" });
    expect(workers).toHaveLength(3);
    expect(notices).toEqual([]);
    expect(report).not.toHaveBeenCalled();
    transport.close();
  });

  it("gives what waited for a restart all its events", async () => {
    const { transport, workers, run } = await connected((worker) => {
      worker.trapOn = runs("margins");
    });
    await run("SET one");
    const events: SessionEvent[] = [];
    transport.onEvent((event) => events.push(event));
    const crash = run("margins treat").catch(() => {});
    await vi.waitFor(() => expect(workers).toHaveLength(2));
    await run("display 1");
    await crash;
    expect(events.map((event) => event.kind)).toEqual(["output"]);
    transport.close();
  });

  it("counts a crash once, by its category alone", async () => {
    const report = vi.spyOn(telemetry, "emitWorkbenchTelemetry");
    const { transport, workers, run } = await connected((worker, nth) => {
      if (nth > 1) worker.trapOn = runs("margins");
    });
    workers[0].trapOnSnapshot = true;
    const codes = { error_type: "transport_error", error_category: "engine_crash" };
    await run("SET smith_income");
    await vi.waitFor(() => expect(transport.status.state).toBe("connected"));
    expect(workers).toHaveLength(2);
    expect(report.mock.calls).toEqual([["workbench_exception", "wasm", { ...codes, rc: null }]]);
    // The workbench reports the commands that fail.
    const error = await run("margins smith_income").catch((err: unknown) => err);
    expect(errorTelemetry(error)).toEqual(codes);
    expect(report).toHaveBeenCalledTimes(1);
    transport.close();
  });
});
