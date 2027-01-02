import { afterEach, describe, expect, it, vi } from "vitest";

import { TransportError } from "../protocol/transport";
import type { DatasetMeta, ExecResult, InspectResult, SessionEvent } from "../protocol/types";
import { flush } from "../test/fakeServe";
import {
  RpcFailure,
  deferred,
  execResult,
  fixtureCard,
  fixturePlot,
  fixtureResult,
  fixtureSession,
} from "../test/session";
import { connectedWorkbench, createWorkbench, disposeWorkbenches } from "../test/workbench";
import { STARTER_DO, describeError, errorTelemetry } from "./store";

afterEach(() => {
  disposeWorkbenches();
});

const meta = () => fixtureResult<DatasetMeta>("dataset_meta.json", "meta");
const inspect = () => fixtureResult<InspectResult>("session_inspect.json", "inspect");

describe("connecting", () => {
  it("asks for a token when there is no session cookie, then signs in", async () => {
    const { store, server, script } = createWorkbench();
    await store.start();
    await flush();
    expect(store.getState().auth.required).toBe(true);
    expect(store.getState().connection.state).toBe("unauthenticated");
    expect(script.requests).toHaveLength(0);

    expect(await store.login("   ")).toBe(false);
    expect(store.getState().auth.error).toBe("Enter the session token.");

    expect(await store.login("not-the-token")).toBe(false);
    expect(store.getState().auth).toMatchObject({ required: true, pending: false });
    expect(store.getState().auth.error).toContain("not accepted");

    expect(await store.login(`  ${server.token}\n`)).toBe(true);
    await vi.waitFor(() => expect(store.getState().meta).not.toBeNull());
    const state = store.getState();
    expect(state.auth).toEqual({ required: false, pending: false, error: null });
    expect(state.connection).toMatchObject({ state: "connected", channel: "ws" });
    expect(state.session?.session_id).toBe("session-1");
    expect(state.inspect?.globals).toEqual({ g1: "hello" });
    expect(state.meta?.variables.map((variable) => variable.name)).toEqual(["grp", "income", "name"]);
    await vi.waitFor(() => expect(store.getState().files.entries.length).toBeGreaterThan(0));
    expect(store.getState().files.dir).toBe(".");
  });

  it("signs in with a bootstrap token straight away", async () => {
    const { store, server } = createWorkbench();
    await store.start(server.token);
    await vi.waitFor(() => expect(store.getState().connection.state).toBe("connected"));
    expect(store.getState().auth.required).toBe(false);
    // The token went to the exchange endpoint and nowhere else.
    expect(server.fetchCalls[0].path).toBe("/api/auth/session");
    for (const socket of server.sockets) expect(socket.url).not.toContain("token");
    for (const call of server.fetchCalls.slice(1)) {
      expect(JSON.stringify(call.body ?? "")).not.toContain(server.token);
      expect(call.url).not.toContain(server.token);
    }
  });

  it("shows what the transport has to tell the user", async () => {
    const { store, transport, server } = createWorkbench();
    const listeners: Array<(message: string) => void> = [];
    Object.assign(transport, {
      onNotice: (listener: (message: string) => void) => {
        listeners.push(listener);
        return () => {};
      },
    });
    await store.start(server.token);
    await vi.waitFor(() => expect(store.getState().connection.state).toBe("connected"));
    for (const listener of listeners) listener("Your data is gone.");
    expect(store.getState().banner).toEqual({
      tone: "warning",
      message: "Your data is gone.",
      rc: null,
    });
  });

  it("connects again when the user asks for it, and says when that fails too", async () => {
    const { store, transport } = createWorkbench();
    const connect = vi.spyOn(transport, "connect");
    connect.mockRejectedValue(new TransportError("network", "No engine."));
    await store.start();
    expect(store.getState().banner).toMatchObject({ tone: "error", message: "No engine." });
    connect.mockRejectedValue(new TransportError("network", "Still none."));
    await store.reconnect();
    expect(store.getState().banner).toMatchObject({ tone: "error", message: "Still none." });
    connect.mockResolvedValue(undefined);
    await store.reconnect();
    expect(store.getState().banner).toBeNull();
    expect(connect).toHaveBeenCalledTimes(3);
  });

  it("starts with an untitled do-file", async () => {
    const { store } = createWorkbench();
    expect(store.getState().doc).toEqual({
      path: null,
      text: STARTER_DO,
      savedText: STARTER_DO,
      loadId: 0,
    });
  });
});

describe("running code", () => {
  it("runs a command and settles its stream entry from the response", async () => {
    const { store, script, server } = await connectedWorkbench();
    const before = script.calls("session.inspect").length;
    await store.run("display 1+1\n\n", "console");

    const state = store.getState();
    expect(state.running).toBeNull();
    expect(state.entries).toHaveLength(1);
    const [entry] = state.entries;
    expect(entry).toMatchObject({
      source: "console",
      code: "display 1+1",
      status: "ok",
      output: "2\n",
      rc: 0,
      message: null,
      card: null,
      plots: [],
    });
    expect(entry.durationMs).not.toBeNull();
    const [request] = script.calls("session.eval");
    expect(request.params).toEqual({ code: "display 1+1" });
    // The id was reserved before sending, so streamed events can be matched to the entry.
    expect(request.id).toBe(entry.requestId);
    expect(server.frames.find((frame) => frame.request.method === "session.eval")?.channel).toBe("ws");
    expect(state.history).toEqual([
      expect.objectContaining({ code: "display 1+1", status: "ok", rc: 0 }),
    ]);
    // State was reloaded afterwards.
    expect(script.calls("session.inspect").length).toBe(before + 1);
  });

  it("ignores blank code", async () => {
    const { store, script } = await connectedWorkbench();
    await store.run("  \n ", "console");
    expect(script.calls("session.eval")).toHaveLength(0);
    expect(store.getState().entries).toHaveLength(0);
  });

  it("shows output as it streams, then the final transcript", async () => {
    const script = fixtureSession();
    const gate = deferred<ExecResult>();
    script.on("session.eval", () => gate.promise);
    const { store, server } = await connectedWorkbench(script);

    const done = store.run('display "hello"\ndisplay 42', "console");
    await vi.waitFor(() => expect(script.calls("session.eval")).toHaveLength(1));
    const running = store.getState().running!;
    expect(running.cancelRequested).toBe(false);
    expect(store.getState().entries[0].status).toBe("running");

    const output = (seq: number, text: string): SessionEvent => ({
      seq,
      request_id: running.requestId,
      kind: "output",
      data: { text },
    });
    server.push(output(1, "hello\n"));
    server.push(output(2, "42\n"));
    await flush();
    expect(store.getState().entries[0].output).toBe("hello\n42\n");
    expect(store.getState().entries[0].status).toBe("running");

    gate.resolve(execResult({ output: "hello\n42\n" }));
    await done;
    expect(store.getState().entries[0]).toMatchObject({ status: "ok", output: "hello\n42\n" });
    expect(store.getState().running).toBeNull();
  });

  it("keeps the streamed transcript when the response was truncated", async () => {
    const script = fixtureSession();
    const gate = deferred<ExecResult>();
    script.on("session.eval", () => gate.promise);
    const { store, server } = await connectedWorkbench(script);
    const done = store.run("list", "console");
    await vi.waitFor(() => expect(store.getState().running).not.toBeNull());
    server.push({
      seq: 1,
      request_id: store.getState().running!.requestId,
      kind: "output",
      data: { text: "a long transcript\n" },
    });
    await flush();
    gate.resolve(execResult({ output: "a long", output_truncated: true }));
    await done;
    expect(store.getState().entries[0]).toMatchObject({
      output: "a long transcript\n",
      outputTruncated: true,
    });
  });

  it("cuts the front of a very long output seldom, and to the limit at the end", async () => {
    const script = fixtureSession();
    const gate = deferred<ExecResult>();
    script.on("session.eval", () => gate.promise);
    const { store, server } = await connectedWorkbench(script);
    const done = store.run("list", "console");
    await vi.waitFor(() => expect(store.getState().running).not.toBeNull());
    const request_id = store.getState().running!.requestId;
    const entry = () => store.getState().entries[0];

    let all = "";
    let shown = "";
    let cuts = 0;
    for (let seq = 1; seq <= 120; seq += 1) {
      let text = "";
      for (let i = 0; i < 400; i += 1) text += `row ${seq}.${i} of the long list\n`;
      all += text;
      server.push({ seq, request_id, kind: "output", data: { text } });
      await flush();
      if (!entry().output.startsWith(shown)) cuts += 1;
      shown = entry().output;
      expect(shown.length).toBeLessThanOrEqual(500_000);
      expect(all.endsWith(shown.slice(-50_000))).toBe(true);
    }
    // Over a million characters came, and 400,000 are kept: it used to be cut with every event.
    expect(all.length).toBeGreaterThan(1_000_000);
    expect(cuts).toBeGreaterThan(0);
    expect(cuts).toBeLessThan(12);

    gate.resolve(execResult({ output: "row 1.0 of the long list\n", output_truncated: true }));
    await done;
    const tail = all.slice(-400_000);
    const kept = tail.slice(tail.indexOf("\n") + 1);
    expect(entry().output).toBe(`[earlier output not shown]\n${kept}`);
  });

  it("reports a Stata error on the entry and on the editor line that caused it", async () => {
    const { store } = await connectedWorkbench();
    await store.run("nosuchcommand", "editor", { firstLine: 4 });
    const state = store.getState();
    expect(state.entries[0]).toMatchObject({ status: "error", rc: 199 });
    expect(state.entries[0].message).toBeTruthy();
    expect(state.diagnostics).toEqual([
      { line: 4, rc: 199, message: state.entries[0].message },
    ]);
    expect(state.history[0]).toMatchObject({ status: "error", rc: 199 });
    // A Stata error is a result, not a failure of the app.
    expect(state.banner).toBeNull();

    // The next editor run clears the marker.
    await store.run("display 1+1", "editor", { firstLine: 0 });
    expect(store.getState().diagnostics).toEqual([]);
  });

  it("refuses a second command while one is running", async () => {
    const script = fixtureSession();
    const gate = deferred<ExecResult>();
    script.on("session.eval", () => gate.promise);
    const { store } = await connectedWorkbench(script);
    const first = store.run("sleep 5000", "console");
    await vi.waitFor(() => expect(script.calls("session.eval")).toHaveLength(1));

    await store.run("display 2", "console");
    expect(script.calls("session.eval")).toHaveLength(1);
    expect(store.getState().entries).toHaveLength(1);
    expect(store.getState().banner).toMatchObject({ tone: "warning" });

    gate.resolve(execResult());
    await first;
    // The warning goes away with the next command.
    script.on("session.eval", () => execResult());
    await store.run("display 2", "console");
    expect(store.getState().banner).toBeNull();
    expect(store.getState().entries).toHaveLength(2);
  });

  it("cancels out of band and settles the entry as cancelled", async () => {
    const script = fixtureSession();
    const gate = deferred<ExecResult>();
    script.on("session.eval", () => gate.promise);
    script.on("session.cancel", (_params, request) => {
      void request;
      return { requested: true, request_id: store.getState().running?.requestId ?? null };
    });
    const { store, server } = await connectedWorkbench(script);
    const done = store.run("mata: while (1) { }", "console");
    await vi.waitFor(() => expect(store.getState().running).not.toBeNull());

    await store.cancel();
    expect(store.getState().running?.cancelRequested).toBe(true);
    const cancel = server.frames.find((frame) => frame.request.method === "session.cancel")!;
    // Not on the socket that is busy with the eval.
    expect(cancel.channel).toBe("http");
    expect(cancel.request).not.toHaveProperty("params");

    gate.resolve(fixtureResult<ExecResult>("session_cancel.json", "cancel_mata_infinite_loop"));
    await done;
    expect(store.getState().entries[0]).toMatchObject({
      status: "cancelled",
      rc: 1,
      message: "--Break--",
    });
    expect(store.getState().running).toBeNull();
    expect(store.getState().history[0]).toMatchObject({ status: "cancelled", rc: 1 });
    expect(store.getState().diagnostics).toEqual([]);

    // Nothing to cancel when idle.
    const sent = script.calls("session.cancel").length;
    await store.cancel();
    expect(script.calls("session.cancel")).toHaveLength(sent);
  });

  it("turns a failed request into a failed entry and a banner", async () => {
    const script = fixtureSession();
    script.on("session.eval", () => {
      throw new RpcFailure(-32000, "the session worker stopped");
    });
    const { store } = await connectedWorkbench(script);
    await store.run("display 1", "console");
    expect(store.getState().entries[0]).toMatchObject({
      status: "error",
      message: "the session worker stopped",
    });
    expect(store.getState().banner).toMatchObject({
      tone: "error",
      message: "the session worker stopped",
    });
    expect(store.getState().running).toBeNull();
    store.dismissBanner();
    expect(store.getState().banner).toBeNull();
  });

  it("clears finished results but keeps the running one", async () => {
    const script = fixtureSession();
    const { store } = await connectedWorkbench(script);
    await store.run("display 1+1", "console");
    const gate = deferred<ExecResult>();
    script.on("session.eval", () => gate.promise);
    const done = store.run("sleep 1", "console");
    await vi.waitFor(() => expect(store.getState().running).not.toBeNull());
    store.clearResults();
    expect(store.getState().entries.map((entry) => entry.code)).toEqual(["sleep 1"]);
    gate.resolve(execResult());
    await done;
    store.clearResults();
    expect(store.getState().entries).toEqual([]);
    // History is a separate record.
    expect(store.getState().history).toHaveLength(2);
  });
});

describe("estimation results", () => {
  function estimating(generation = 3) {
    const script = fixtureSession();
    let estimated = false;
    script.on("session.eval", (params) => {
      if (!String(params.code).includes("reghdfe")) return execResult();
      estimated = true;
      return execResult({
        output: "",
        estimation_changed: true,
        estimation_card: fixtureCard(generation),
      });
    });
    script.on("session.inspect", () =>
      estimated
        ? {
            ...inspect(),
            has_esample: true,
            estimation_generation: generation,
            e: {
              scalars: { N: 6 },
              macros: { cmd: "reghdfe", absvars: "firm", clustvar: "firm" },
              matrices: {},
            },
          }
        : inspect(),
    );
    script.on("dataset.meta", () =>
      estimated ? { ...meta(), has_esample: true, estimation_generation: generation } : meta(),
    );
    return script;
  }

  it("attaches the regression card and what e() adds to it", async () => {
    const { store } = await connectedWorkbench(estimating());
    await store.run("reghdfe y x, absorb(firm) vce(cluster firm)", "editor", { firstLine: 0 });
    const [entry] = store.getState().entries;
    expect(entry.card?.cmd).toBe("regress");
    expect(entry.card?.estimation_generation).toBe(3);
    expect(entry.cardExtras).toEqual({ absorbed: "firm", clustvar: "firm" });
    expect(store.getState().meta?.has_esample).toBe(true);
  });

  it("highlights e(sample) only while there is one", async () => {
    const script = estimating();
    const { store } = await connectedWorkbench(script);
    // No estimates yet: the request is ignored.
    store.setEsampleHighlight(true, true);
    expect(store.getState().esampleHighlight).toBe(false);
    const focus = store.getState().dataFocus;

    await store.run("reghdfe y x, absorb(firm)", "console");
    store.setEsampleHighlight(true, true);
    expect(store.getState().esampleHighlight).toBe(true);
    // The data browser is asked to come into view.
    expect(store.getState().dataFocus).toBe(focus + 1);

    // The estimates are cleared: the highlight goes with them.
    script.on("dataset.meta", () => meta());
    script.on("session.inspect", () => inspect());
    await store.run("clear", "console");
    expect(store.getState().esampleHighlight).toBe(false);
  });

  it("leaves the extras off when e() belongs to a later estimation", async () => {
    const script = estimating(3);
    const { store } = await connectedWorkbench(script);
    script.on("session.inspect", () => ({ ...inspect(), estimation_generation: 4 }));
    await store.run("reghdfe y x, absorb(firm)", "console");
    expect(store.getState().entries[0].card).not.toBeNull();
    expect(store.getState().entries[0].cardExtras).toBeNull();
  });
});

describe("the variable list", () => {
  type Reply = Omit<DatasetMeta, "variables"> & {
    variables: DatasetMeta["variables"] | null;
    variables_token?: string;
  };
  const named = (name: string) => ({ ...meta().variables[0], name });

  /** A server that leaves out a list the request names. `list` is what it has right now. */
  const listing = () => {
    const script = fixtureSession();
    const server = { list: [named("a")], revision: 1 };
    const answer = (params: Record<string, unknown>): Reply => {
      const token = `t:${JSON.stringify(server.list)}`;
      return {
        ...meta(),
        n_vars: server.list.length,
        dataset_revision: server.revision,
        variables: params.variables_token === token ? null : server.list,
        ...(params.variables_token === undefined ? {} : { variables_token: token }),
      };
    };
    script.on("dataset.meta", answer);
    const names = (store: { getState(): { meta: DatasetMeta | null } }) =>
      store.getState().meta?.variables.map((variable) => variable.name);
    return { script, server, answer, names };
  };

  it("is asked for once and stays the same array until a command changes it", async () => {
    const { script, server, names } = listing();
    const { store } = await connectedWorkbench(script);
    const first = store.getState().meta!;
    expect(names(store)).toEqual(["a"]);
    expect(script.calls("dataset.meta")[0].params).toEqual({ variables_token: "" });

    server.revision = 2;
    await store.run("replace a = a", "console");
    const second = store.getState().meta!;
    expect(second.variables).toBe(first.variables);
    // Everything else is what the server just said.
    expect(second.dataset_revision).toBe(2);
    expect(second).not.toHaveProperty("variables_token");

    server.list = [named("a"), named("b")];
    await store.run("generate b = 1", "console");
    expect(names(store)).toEqual(["a", "b"]);
    server.list = [named("a")];
    await store.run("drop b", "console");
    expect(names(store)).toEqual(["a"]);
  });

  it("follows the newest question when answers overtake each other", async () => {
    const { script, server, answer, names } = listing();
    const { store } = await connectedWorkbench(script);
    const slow = deferred<void>();
    script.on("dataset.meta", async (params) => {
      const reply = answer(params);
      await slow.promise;
      return reply;
    });
    // Asked while the list is ["a"]: left out, and still on its way.
    const early = store.refresh();
    await flush();
    script.on("dataset.meta", answer);
    server.list = [named("z")];
    await store.refresh();
    expect(names(store)).toEqual(["z"]);
    slow.resolve();
    await early;
    expect(names(store)).toEqual(["z"]);
    await store.refresh();
    expect(names(store)).toEqual(["z"]);
  });

  it("is never taken from an answer about another list", async () => {
    const { script, server, answer, names } = listing();
    const { store } = await connectedWorkbench(script);
    server.list = [named("other")];
    script.on("dataset.meta", (params) =>
      params.variables_token === undefined
        ? answer(params)
        : { ...answer(params), variables: null },
    );
    await store.refresh();
    expect(names(store)).toEqual(["other"]);
  });

  it("comes whole from a server that knows no tokens", async () => {
    const { script, server, answer, names } = listing();
    script.on("dataset.meta", () => answer({}));
    const { store } = await connectedWorkbench(script);
    server.list = [named("a"), named("b")];
    await store.refresh();
    expect(names(store)).toEqual(["a", "b"]);
    expect(script.calls("dataset.meta").at(-1)?.params).toEqual({ variables_token: "" });
  });
});

describe("plots", () => {
  it("fetches a plot the event stream did not deliver", async () => {
    const script = fixtureSession();
    script.on("session.eval", () => execResult({ output: "", plots_added: ["plot-1"] }));
    const { store } = await connectedWorkbench(script);
    await store.run("histogram x, bin(2)", "console");
    expect(script.calls("plots.get").map((request) => request.params)).toEqual([{ id: "plot-1" }]);
    expect(store.getState().entries[0].plots.map((plot) => plot.id)).toEqual(["plot-1"]);
    expect(store.getState().entries[0].plots[0].kind).toBe("histogram");
  });

  it("uses the plot_added event when it arrives first", async () => {
    const script = fixtureSession();
    const gate = deferred<ExecResult>();
    script.on("session.eval", () => gate.promise);
    const { store, server } = await connectedWorkbench(script);
    const done = store.run("histogram x, bin(2)", "console");
    await vi.waitFor(() => expect(store.getState().running).not.toBeNull());
    const requestId = store.getState().running!.requestId;
    const event: SessionEvent = {
      seq: 1,
      request_id: requestId,
      kind: "plot_added",
      data: { plot: fixturePlot() },
    };
    server.push(event);
    await flush();
    // The plot is on screen while the command is still running.
    expect(store.getState().entries[0].plots).toHaveLength(1);

    gate.resolve(execResult({ output: "", plots_added: ["plot-1"] }));
    await done;
    expect(script.calls("plots.get")).toHaveLength(0);
    expect(store.getState().entries[0].plots).toHaveLength(1);
  });
});

describe("events from elsewhere", () => {
  it("shows work started by another client and reloads state it changed", async () => {
    const { store, server, script } = await connectedWorkbench();
    const inspects = script.calls("session.inspect").length;
    server.push({ seq: 1, request_id: "other-7", kind: "output", data: { text: "from afar\n" } });
    await flush();
    const [entry] = store.getState().entries;
    expect(entry).toMatchObject({
      source: "system",
      status: "running",
      requestId: "other-7",
      output: "from afar\n",
    });

    server.push({
      seq: 2,
      request_id: "other-7",
      kind: "state_changed",
      data: {
        changes: ["dataset"],
        dataset_revision: 9,
        structural_revision: 2,
        n_obs: 3,
        n_vars: 3,
        estimation_generation: 0,
        working_directory: ".",
      },
    } as SessionEvent);
    server.push({
      seq: 3,
      request_id: "other-7",
      kind: "error",
      data: { rc: 111, message: "variable z not found" },
    });
    await flush();
    expect(store.getState().entries[0]).toMatchObject({
      status: "error",
      rc: 111,
      message: "variable z not found",
    });
    // The refresh is debounced.
    await vi.waitFor(() =>
      expect(script.calls("session.inspect").length).toBe(inspects + 1),
    );
  });
});

describe("files", () => {
  it("browses the workspace", async () => {
    const { store, script } = await connectedWorkbench();
    expect(store.getState().files.entries.map((entry) => entry.name)).toEqual([
      "data",
      "sub",
      "analysis.do",
      "inner.do",
    ]);
    await store.openEntry({ path: "sub", kind: "dir", extension: null });
    expect(script.calls("files.list").at(-1)?.params).toEqual({ dir: "sub" });
    expect(store.getState().files.dir).toBe("sub");

    await store.listFiles("..");
    expect(store.getState().files.error).toBeTruthy();
    expect(store.getState().files.loading).toBe(false);
  });

  it("opens, edits, saves and runs a do-file", async () => {
    const { store, script } = await connectedWorkbench();
    store.setFilesOpen(true);
    await store.openEntry({ path: "analysis.do", kind: "file", extension: "do" });
    let state = store.getState();
    expect(state.doc).toMatchObject({
      path: "analysis.do",
      text: "display 2+2\n",
      savedText: "display 2+2\n",
      loadId: 1,
    });
    expect(state.files.open).toBe(false);

    // Unchanged: run it as it is on disk.
    await store.runDocument();
    expect(script.calls("files.write_do")).toHaveLength(0);
    expect(script.calls("session.run_file").at(-1)?.params).toEqual({ path: "analysis.do" });
    expect(store.getState().entries.at(-1)).toMatchObject({
      source: "file",
      code: 'do "analysis.do"',
      status: "ok",
    });

    // Edited: saved first, so what runs is what is on screen.
    store.setDocText("display 3+3\n");
    await store.runDocument();
    expect(script.calls("files.write_do").at(-1)?.params).toEqual({
      path: "analysis.do",
      content: "display 3+3\n",
    });
    state = store.getState();
    expect(state.doc.savedText).toBe("display 3+3\n");
    expect(script.calls("session.run_file")).toHaveLength(2);
    const order = script.requests
      .map((request) => request.method)
      .filter((method) => method === "files.write_do" || method === "session.run_file");
    expect(order).toEqual(["session.run_file", "files.write_do", "session.run_file"]);
  });

  it("marks the failing line of a do-file that is open in the editor", async () => {
    const script = fixtureSession();
    const source = 'display "before"\nnosuchcommand\ndisplay "after"\n';
    script.on("files.read_do", () => ({ path: "sub/fail.do", content: source, bytes: 48, lossy: false }));
    script.on("session.run_file", () => ({
      ...fixtureResult<ExecResult>("session_run_file.json", "run_stops_at_error"),
      output: ". display \"before\"\nbefore\n. nosuchcommand\n",
      error: { rc: 199, message: "command nosuchcommand is unrecognized" },
    }));
    const { store } = await connectedWorkbench(script);
    await store.openDo("sub/fail.do");
    await store.runDocument();
    expect(store.getState().diagnostics).toEqual([
      { line: 1, rc: 199, message: "command nosuchcommand is unrecognized" },
    ]);
    store.clearDiagnostics();
    expect(store.getState().diagnostics).toEqual([]);
  });

  it("evaluates an unsaved buffer directly and asks for a name before saving", async () => {
    const { store, script } = await connectedWorkbench();
    store.newDoc();
    expect(store.getState().doc).toMatchObject({ path: null, text: "" });
    await store.runDocument();
    expect(script.calls("session.eval")).toHaveLength(0);

    store.setDocText("display 1+1\n");
    await store.runDocument();
    expect(script.calls("session.eval").at(-1)?.params).toEqual({ code: "display 1+1", selection: true });
    expect(script.calls("session.run_file")).toHaveLength(0);

    expect(await store.saveDoc()).toBe(false);
    expect(store.getState().banner).toMatchObject({ tone: "info" });
    expect(await store.saveDoc("sub/new")).toBe(true);
    expect(store.getState().doc).toMatchObject({ path: "sub/new.do", savedText: "display 1+1\n" });
  });

  it("opens a dataset through files.open_dta and shows it in the stream", async () => {
    const { store, script } = await connectedWorkbench();
    const focus = store.getState().dataFocus;
    const metas = script.calls("dataset.meta").length;
    await store.openEntry({ path: "data/out", kind: "file", extension: "dta" });
    expect(script.calls("files.open_dta").at(-1)?.params).toEqual({ path: "data/out" });
    const entry = store.getState().entries.at(-1)!;
    expect(entry).toMatchObject({ source: "system", status: "ok", rc: 0 });
    expect(entry.code).toMatch(/^use ".*out\.dta", clear$/);
    expect(entry.output).toMatch(/observations, .* variables\)$/);
    expect(store.getState().dataFocus).toBe(focus + 1);
    expect(script.calls("dataset.meta").length).toBe(metas + 1);
  });

  it("imports a CSV through files.import_data and clears stale error banners on next run", async () => {
    const { store, script } = await connectedWorkbench();
    script.on("files.import_data", (params) => ({
      path: String(params.path),
      n_obs: 3,
      n_vars: 4,
      dataset_revision: 2,
      structural_revision: 2,
    }));
    // Seed a stale error banner first.
    expect(await store.openDo("sub/none.do")).toBe(false);
    expect(store.getState().banner).toMatchObject({ tone: "error", rc: 601 });

    await store.openEntry({ path: "My Data (Final v2).csv", kind: "file", extension: "csv" });
    expect(script.calls("files.import_data").at(-1)?.params).toEqual({
      path: "My Data (Final v2).csv",
    });
    expect(store.getState().banner).toBeNull();
    const entry = store.getState().entries.at(-1)!;
    expect(entry).toMatchObject({ source: "system", status: "ok", rc: 0 });
    expect(entry.code).toBe('import delimited "My Data (Final v2).csv", clear');
  });

  it("reports files it cannot open, with the Stata return code", async () => {
    const { store } = await connectedWorkbench();
    expect(await store.openDo("sub/none.do")).toBe(false);
    expect(store.getState().banner).toMatchObject({ tone: "error", rc: 601 });
    await store.openEntry({ path: "notes.txt", kind: "file", extension: "txt" });
    expect(store.getState().banner).toMatchObject({ tone: "info" });
  });
});

describe("browse, edit and doedit", () => {
  const browse = (variable: string | null, observation: number | null, value_labels = true) =>
    execResult({ windows: [{ window: "data", variable, observation, value_labels }] });
  const doedit = (path: string | null) => execResult({ windows: [{ window: "editor", path }] });

  it("bring the data into view, and the keyboard with it from the command line only", async () => {
    const script = fixtureSession();
    script.on("session.eval", () => browse("income", 3, false));
    const { store } = await connectedWorkbench(script);
    const { dataFocus, dataView } = store.getState();
    await store.run("browse income in 3, nolabel", "console");
    expect(store.getState().dataFocus).toBe(dataFocus + 1);
    expect(store.getState().valueLabels).toBe(false);
    expect(store.getState().dataView).toEqual({
      variable: "income",
      observation: 3,
      focus: true,
      tick: dataView.tick + 1,
    });

    script.on("session.eval", () => browse(null, null));
    await store.run("browse", "editor");
    expect(store.getState().dataFocus).toBe(dataFocus + 2);
    expect(store.getState().valueLabels).toBe(true);
    expect(store.getState().dataView).toMatchObject({ variable: null, focus: false });

    script.on("session.eval", () => execResult());
    await store.run("display 1", "console");
    expect(store.getState().dataFocus).toBe(dataFocus + 2);
  });

  it("leave a session alone that has begun meanwhile", async () => {
    const script = fixtureSession();
    script.on("session.eval", () => browse("income", 3, false));
    const { store } = await connectedWorkbench(script);
    const { dataFocus, dataView } = store.getState();
    // The session changes while the workbench reads the dataset after the command.
    let session = 1;
    let clear = false;
    script.on("dataset.meta", () => {
      if (clear) store.clearResults();
      store["enterSession"](`session-${(session += 1)}`);
      return meta();
    });
    for (clear of [false, true]) {
      const before = session;
      await store.run("browse income in 3, nolabel", "console");
      expect(session).toBeGreaterThan(before);
      expect(store.getState().sessionId).toBe(`session-${session}`);
      expect(store.getState()).toMatchObject({ dataFocus, dataView, valueLabels: true });
    }
  });

  it("leave the second session alone when the command ran before the first was known", async () => {
    const script = fixtureSession();
    script.on("session.eval", () => browse("income", 3, false));
    const { store } = await connectedWorkbench(script);
    const { dataFocus, dataView } = store.getState();
    script.on("dataset.meta", () => {
      store["enterSession"]("session-1");
      if (clear) store.clearResults();
      if (next) store["enterSession"]("session-2");
      return meta();
    });
    let clear = true;
    let next = true;
    for ([clear, next] of [
      [true, true],
      [false, true],
    ]) {
      store["set"]({ sessionId: null });
      await store.run("browse income in 3, nolabel", "console");
      expect(store.getState().sessionId).toBe("session-2");
      expect(store.getState()).toMatchObject({ dataFocus, dataView, valueLabels: true });
    }
    // In its own session the command still does what it says.
    [clear, next] = [false, false];
    store["set"]({ sessionId: null });
    await store.run("browse income in 3, nolabel", "console");
    expect(store.getState()).toMatchObject({ dataFocus: dataFocus + 1, valueLabels: false });
  });

  it("open no do-file that a session before this one asked for", async () => {
    const script = fixtureSession();
    script.on("session.eval", () => doedit("analysis.do"));
    const { store, server } = await connectedWorkbench(script);
    store.newDoc();
    const { doc, editorFocus } = store.getState();
    const read = vi.fn((params: { path: string }) => {
      server.sessionId = "session-9";
      store["enterSession"]("session-9");
      return { path: params.path, content: "display 1\n", bytes: 10, lossy: false };
    });
    script.on("files.read_do", read);
    await store.run("doedit analysis.do", "console");
    await vi.waitFor(() => expect(read).toHaveBeenCalledOnce());
    await new Promise((done) => setTimeout(done));
    expect(store.getState()).toMatchObject({ doc, editorFocus, sessionId: "session-9" });
  });

  it("show no error of a do-file that a session before this one asked for", async () => {
    const script = fixtureSession();
    script.on("session.eval", () => doedit("analysis.do"));
    const { store, server } = await connectedWorkbench(script);
    store.newDoc();
    const read = vi.fn(() => {
      server.sessionId = "session-9";
      store["enterSession"]("session-9");
      throw new RpcFailure(-32002, "analysis.do not found", { rc: 601 });
    });
    script.on("files.read_do", read);
    await store.run("doedit analysis.do", "console");
    await vi.waitFor(() => expect(read).toHaveBeenCalledOnce());
    await new Promise((done) => setTimeout(done));
    expect(store.getState().banner).toBeNull();
    // Asked for in this session, it does.
    await store.openDo("gone.do");
    expect(store.getState().banner?.message).toContain("not found");
  });

  it("open the do-file, but never over unsaved changes without asking", async () => {
    const script = fixtureSession();
    script.on("session.eval", () => doedit("analysis.do"));
    const { store } = await connectedWorkbench(script);
    store.newDoc();
    const focus = store.getState().editorFocus;
    await store.run("doedit analysis", "console");
    await vi.waitFor(() => expect(store.getState().editorFocus).toBe(focus + 1));
    expect(store.getState().doc.path).toBe("analysis.do");

    // The open file is not read again: what was typed stays.
    store.setDocText("display 5\n");
    const reads = script.calls("files.read_do").length;
    await store.run("doedit analysis", "console");
    script.on("session.eval", () => doedit(null));
    await store.run("doedit", "console");
    expect(store.getState().editorFocus).toBe(focus + 3);
    expect(script.calls("files.read_do")).toHaveLength(reads);

    script.on("session.eval", () => doedit("sub/fail.do"));
    await store.run("doedit sub/fail", "console");
    await flush();
    expect(store.getState().doc).toMatchObject({ path: "analysis.do", text: "display 5\n" });
    expect(store.getState().editorFocus).toBe(focus + 3);
    expect(store.getState().discardPrompt?.next).toEqual({ kind: "open", path: "sub/fail.do" });
  });
});

describe("telemetry", () => {
  /** A workbench that reports as the browser build does, and the request bodies it posts. */
  async function reportingWorkbench(script = fixtureSession()) {
    const workbench = await connectedWorkbench(script);
    Object.defineProperty(workbench.transport, "kind", { value: "wasm" });
    const meta = document.createElement("meta");
    meta.name = "rustata-posthog-key";
    meta.content = "phc_testkey12345678";
    document.head.append(meta);
    const posted: string[] = [];
    vi.stubGlobal("fetch", async (_url: string, init: RequestInit) => {
      posted.push(String(init.body));
      return new Response("{}");
    });
    const events = () =>
      posted.map((body) => JSON.parse(body) as { event: string; properties: object });
    return { ...workbench, posted, events };
  }

  afterEach(() => {
    vi.unstubAllGlobals();
    document.querySelector('meta[name="rustata-posthog-key"]')?.remove();
  });

  it.each(["data/smith.dta", "/data/irb/smith.dta", "~/irb/smith.dta", "C:\\irb\\smith.dta", "smith"])(
    "reports a missing %s by its codes alone",
    async (path) => {
      const script = fixtureSession();
      const message = `file ${path} not found`;
      script.on("files.open_dta", () => {
        throw new RpcFailure(-32002, message, { rc: 601, path });
      });
      const { store, posted, events } = await reportingWorkbench(script);
      await store.openDta(path);
      // The user still sees which file is missing.
      expect(store.getState().banner).toMatchObject({ message, rc: 601 });
      const [{ event, properties }] = events();
      expect(event).toBe("workbench_exception");
      expect(properties).toEqual({
        surface: "wasm",
        app_version: expect.any(String),
        $process_person_profile: false,
        error_type: "rpc_error",
        error_category: "file_error",
        rc: 601,
      });
      expect(posted.join()).not.toMatch(/smith|irb/);
    },
  );

  it("never sends the message of any other failed request", async () => {
    const script = fixtureSession();
    const { store, posted, events } = await reportingWorkbench(script);
    script.on("session.eval", () => {
      throw new RpcFailure(-32000, "variable smith_income not found");
    });
    await store.run("display 1", "console");
    script.on("session.run_file", () => {
      throw new RpcFailure(-32001, "cannot read ../smith: it resolves outside the workspace root", {
        rc: 603,
      });
    });
    await store.runFile("../smith");
    expect(events().map(({ properties }) => properties)).toEqual([
      expect.objectContaining({ error_type: "rpc_error", error_category: "other", rc: null }),
      expect.objectContaining({ error_category: "workspace_denied", rc: 603 }),
    ]);
    expect(posted.join()).not.toMatch(/smith|error_message/);
    expect(errorTelemetry(new TransportError("network", "smith.dta"))).toEqual({
      error_type: "transport_error",
      error_category: "network",
    });
    expect(errorTelemetry("smith.dta")).toEqual({
      error_type: "client_error",
      error_category: "other",
    });
  });

  it("names the command that stopped several commands or a do-file, if it is a public one", async () => {
    const script = fixtureSession();
    const { store, posted, events } = await reportingWorkbench(script);
    const stopped = (command: string | null, rest = {}) =>
      execResult({
        ok: false,
        rc: 111,
        output: "",
        error: { rc: 111, message: "variable smith_income not found", command },
        ...rest,
      });
    script.on("session.eval", () => stopped("su"));
    await store.run("use smith\nsu smith_income", "editor");
    await store.run("su smith_income", "console");
    script.on("session.run_file", () => stopped("clean_smith"));
    await store.runFile("sub/fail.do");
    script.on("session.eval", () => stopped("regress", { cancelled: true }));
    await store.run("use smith\nregress smith_income", "editor");
    expect(events().map(({ properties }) => properties)).toEqual([
      expect.objectContaining({ command_verb: "script", rc: 111, failed_command: "summarize" }),
      expect.not.objectContaining({ failed_command: expect.anything() }),
      expect.objectContaining({ command_verb: "do", failed_command: "other" }),
      expect.not.objectContaining({ failed_command: expect.anything() }),
    ]);
    expect(posted.join()).not.toMatch(/smith|income/);
  });

  it("reports the format of an import, not a name without an extension", async () => {
    const script = fixtureSession();
    script.on("files.import_data", ({ path }) => ({ path, n_obs: 3, n_vars: 4 }));
    const { store, posted, events } = await reportingWorkbench(script);
    await store.importWorkspaceData("smith/wave.CSV");
    await store.importWorkspaceData("wave");
    expect(events().map(({ properties }) => properties)).toEqual([
      expect.objectContaining({ format: "csv" }),
      expect.objectContaining({ format: "other" }),
    ]);
    expect(posted.join()).not.toMatch(/smith|wave/);
  });
});

describe("view state", () => {
  it("tracks the grid options, the inspector tab and the command-line draft", async () => {
    const { store } = createWorkbench();
    expect(store.getState().valueLabels).toBe(true);
    store.setValueLabels(false);
    expect(store.getState().valueLabels).toBe(false);
    store.setInspectorTab("history");
    expect(store.getState().inspectorTab).toBe("history");
    store.setConsoleDraft("regress y x");
    store.setConsoleDraft("regress y x");
    expect(store.getState().consoleDraft).toEqual({ text: "regress y x", tick: 2 });
  });

  it("notifies subscribers and stops after unsubscribe", () => {
    const { store } = createWorkbench();
    const listener = vi.fn();
    const off = store.subscribe(listener);
    store.setValueLabels(false);
    expect(listener).toHaveBeenCalledTimes(1);
    off();
    store.setValueLabels(true);
    expect(listener).toHaveBeenCalledTimes(1);
  });
});

describe("helpers", () => {
  it("describeError keeps the server's words", () => {
    expect(describeError(new Error("boom"))).toEqual({ tone: "error", message: "boom", rc: null });
    expect(describeError("plain")).toEqual({ tone: "error", message: "plain", rc: null });
  });
});
