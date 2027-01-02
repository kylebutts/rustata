import { afterEach, describe, expect, it, vi } from "vitest";

import type { WorkerInboundMessage, WorkerOutboundMessage } from "./wasm.worker";

/** An engine whose calls fail with what `globalThis.engineFails` returns. */
const ENGINE = `
export default async () => ({});
const fail = () => { throw globalThis.engineFails(); };
export class WasmWorkbench {
  seed_tutorials() {}
  list_workspace_files() { return "[]"; }
  handle_request(request) { return request; }
  import_data_file() { fail(); }
  upload_file() { fail(); }
  export_checkpoint() { fail(); }
}
`;

/** What a real trap throws. The module is `(module (func (export "f") unreachable))`. */
function trap(): unknown {
  const module = new WebAssembly.Module(
    new Uint8Array([
      0, 97, 115, 109, 1, 0, 0, 0, 1, 4, 1, 96, 0, 0, 3, 2, 1, 0, 7, 5, 1, 1, 102, 0, 0, 10, 5, 1,
      3, 0, 0, 11,
    ]),
  );
  try {
    (new WebAssembly.Instance(module).exports.f as () => void)();
  } catch (err) {
    return err;
  }
  throw new Error("it did not trap");
}

describe("the worker of the browser engine", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  async function start(error: () => unknown) {
    vi.resetModules();
    const posted: WorkerOutboundMessage[] = [];
    const worker = {
      postMessage: (message: WorkerOutboundMessage) => posted.push(message),
      onmessage: null as ((event: { data: WorkerInboundMessage }) => Promise<void>) | null,
    };
    vi.stubGlobal("self", worker);
    vi.stubGlobal("engineFails", error);
    await import("./wasm.worker");
    const send = async (data: WorkerInboundMessage) => {
      await worker.onmessage!({ data });
      return posted.at(-1)!;
    };
    const init = (restoreFiles?: Array<{ path: string; bytes: Uint8Array }>) =>
      send({
        type: "init",
        // The name of the file that the worker adds is a comment.
        wasmBaseUrl: `data:text/javascript,${encodeURIComponent(ENGINE)}//`,
        engine: {} as WebAssembly.Module,
        seedTutorials: false,
        restoreFiles,
      });
    return { init, send };
  }

  const importing = { type: "import_data", callId: 1, path: "x.csv" } as const;
  const next = { type: "rpc", callId: 2, requestJson: "{}" } as const;

  it.each([
    "file /workspace/unreachable.csv not found (r(601))",
    "file /workspace/out of memory.csv not found (r(601))",
    "file /workspace/recursive use of an object.xlsx could not be read (r(603))",
  ])("keeps an engine that answers: %s", async (message) => {
    const { init, send } = await start(() => message);
    expect(await init()).toMatchObject({ type: "ready" });
    expect(await send(importing)).toEqual({ type: "error", callId: 1, message });
    expect(await send(next)).toMatchObject({ type: "rpc_result" });
  });

  it("keeps an engine that has no memory for a copy of the session", async () => {
    const { init, send } = await start(() => "cannot save the session: out of memory (r(603))");
    await init();
    const snapshot = await send({ type: "snapshot", callId: 1, haveParts: [] });
    expect(snapshot).toMatchObject({ type: "snapshot_result", files: [], session: undefined });
    expect(await send(next)).toMatchObject({ type: "rpc_result" });
  });

  it("keeps an engine when the browser refuses memory for a copy", async () => {
    const { init, send } = await start(() => new RangeError("Array buffer allocation failed"));
    await init();
    expect(await send(importing)).toMatchObject({ type: "error" });
    expect(await send(next)).toMatchObject({ type: "rpc_result" });
  });

  it.each<[string, () => unknown]>([
    ["a trap", trap],
    ["a call it was left in", () => new Error("recursive use of an object detected which would")],
    ["a full stack", () => new RangeError("Maximum call stack size exceeded")],
  ])("gives the engine up after %s", async (_, error) => {
    const { init, send } = await start(error);
    await init();
    expect(await send(importing)).toMatchObject({ type: "fatal", callId: 1 });
    expect(await send(next)).toMatchObject({ type: "error" });
  });

  it.each<[string, () => unknown]>([
    ["a trap", trap],
    ["no memory", () => new RangeError("WebAssembly.instantiate(): Out of memory")],
  ])("tells a crash at the start from an engine that did not arrive: %s", async (_, error) => {
    const { init } = await start(error);
    const files = [{ path: "big.dta", bytes: new Uint8Array(1) }];
    expect(await init(files)).toMatchObject({ type: "init_error", stage: "engine", crashed: true });
  });
});
