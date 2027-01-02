import { EditorView } from "@codemirror/view";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { App } from "./App";
import { boot } from "./boot";
import type { DatasetMeta, ExecResult, InspectResult } from "./protocol/types";
import { WebSocketTransport } from "./protocol/websocket";
import { SYNTHETIC_ROWS, makePageLoader, syntheticMeta } from "./test/dataset";
import { FakeServe } from "./test/fakeServe";
import {
  deferred,
  execResult,
  fixtureCard,
  fixtureResult,
  fixtureSession,
  interrupted,
  type SessionScript,
} from "./test/session";
import { createWorkbench, disposeWorkbenches, type Workbench } from "./test/workbench";
import { TESTIDS } from "./testids";

const byId = (id: string) => screen.getByTestId(id);
const queryId = (id: string) => screen.queryByTestId(id);
const status = () => byId(TESTIDS.connectionStatus);
const connected = () => waitFor(() => expect(status()).toHaveAttribute("data-state", "connected"));

/** jsdom lays nothing out: give the data grid's scroller a viewport ten rows tall. */
function giveGridAViewport() {
  const size = (element: Element, value: number) =>
    element.getAttribute("data-testid") === TESTIDS.dataGridScroller ? value : 0;
  vi.spyOn(Element.prototype, "clientWidth", "get").mockImplementation(function (this: Element) {
    return size(this, 900);
  });
  vi.spyOn(Element.prototype, "clientHeight", "get").mockImplementation(function (this: Element) {
    return size(this, 46 + 10 * 26);
  });
}

async function mount(script: SessionScript = fixtureSession()): Promise<Workbench> {
  const workbench = createWorkbench(script);
  render(<App store={workbench.store} />);
  await act(async () => {
    await workbench.store.start(workbench.server.token);
  });
  await connected();
  await waitFor(() => expect(byId(TESTIDS.datasetShape)).toBeInTheDocument());
  return workbench;
}

async function typeCommand(code: string) {
  fireEvent.change(byId(TESTIDS.commandInput), { target: { value: code } });
  await act(async () => {
    fireEvent.submit(byId(TESTIDS.commandInput).closest("form")!);
  });
}

const entries = () => screen.queryAllByTestId(TESTIDS.streamEntry);
const lastEntry = () => entries().at(-1)!;
const settledEntries = (count: number) =>
  waitFor(() => {
    expect(entries()).toHaveLength(count);
    expect(lastEntry()).not.toHaveAttribute("data-status", "running");
  });

afterEach(() => {
  disposeWorkbenches();
  window.localStorage.clear();
  window.history.replaceState(null, "", "/");
  document.documentElement.removeAttribute("data-theme");
});

describe("signing in", () => {
  it("asks for the token, rejects a wrong one, and connects with the right one", async () => {
    const { store, server, script } = createWorkbench();
    render(<App store={store} />);
    await act(async () => {
      await store.start();
    });

    const modal = await screen.findByTestId(TESTIDS.loginModal);
    expect(within(modal).getByRole("dialog")).toHaveAttribute("aria-modal", "true");
    expect(status()).toHaveAttribute("data-state", "unauthenticated");
    expect(status()).toHaveTextContent("Sign-in required");
    const input = byId(TESTIDS.tokenInput) as HTMLInputElement;
    // The token is typed like a password and never offered back by the browser.
    expect(input.type).toBe("password");
    expect(input).toHaveAttribute("autocomplete", "off");
    expect(byId(TESTIDS.loginSubmit)).toBeDisabled();
    // Nothing can run before sign-in.
    expect(byId(TESTIDS.runButton)).toBeDisabled();
    expect(script.requests).toHaveLength(0);

    fireEvent.change(input, { target: { value: "a-wrong-token" } });
    await act(async () => {
      fireEvent.click(byId(TESTIDS.loginSubmit));
    });
    const error = await screen.findByTestId(TESTIDS.loginError);
    expect(error).toHaveAttribute("role", "alert");
    expect(error).toHaveTextContent("not accepted");
    expect(input).toHaveAttribute("aria-invalid", "true");

    fireEvent.change(input, { target: { value: server.token } });
    await act(async () => {
      fireEvent.click(byId(TESTIDS.loginSubmit));
    });
    await connected();
    expect(queryId(TESTIDS.loginModal)).toBeNull();
    expect(status()).toHaveAttribute("data-channel", "ws");
    // That it works needs no words on screen.
    expect(status()).toHaveTextContent("Connected");
    expect(status()).toHaveClass("sr-only");
    expect(queryId(TESTIDS.settingsButton)).toBeNull();

    // The token went to the exchange endpoint only; the socket authenticates with the cookie.
    expect(server.fetchCalls.filter((call) => call.path === "/api/auth/session")).toHaveLength(2);
    expect(server.hasCookie).toBe(true);
    for (const socket of server.sockets) {
      expect(new URL(socket.url).search).toBe("");
      expect(socket.url).not.toContain(server.token);
    }
    expect(document.body.innerHTML).not.toContain(server.token);
  });

  it("boots from a one-time #token= link and scrubs it from the address bar", async () => {
    const server = new FakeServe();
    server.respond = fixtureSession().respond;
    // The page URL is the real default: endpoints resolve against `document.baseURI`.
    const transport = new WebSocketTransport({
      fetch: server.fetch,
      WebSocket: server.WebSocket,
      reconnect: false,
    });
    const replaceState = vi.spyOn(window.history, "replaceState");
    window.history.pushState(null, "", `/?tab=data#token=${server.token}`);
    const container = document.createElement("div");
    document.body.append(container);

    let workbench!: ReturnType<typeof boot>;
    await act(async () => {
      workbench = boot(container, transport);
    });
    try {
      // Scrubbed synchronously, before the first request, keeping the rest of the URL.
      expect(replaceState).toHaveBeenCalledTimes(1);
      expect(replaceState.mock.calls[0][2]).toBe("/?tab=data");
      expect(window.location.search).toBe("?tab=data");
      expect(window.location.hash).toBe("");
      expect(window.location.href).not.toContain("token");

      await connected();
      expect(queryId(TESTIDS.loginModal)).toBeNull();
      expect(status()).toHaveAttribute("data-channel", "ws");

      // Exchanged once for the cookie...
      const exchanges = server.fetchCalls.filter((call) => call.path === "/api/auth/session");
      expect(exchanges).toHaveLength(1);
      expect(exchanges[0].init.method).toBe("POST");
      expect(exchanges[0].init.credentials).toBe("same-origin");
      expect(exchanges[0].url).not.toContain(server.token);
      // ...and never sent anywhere else: not on the WebSocket URL, not in later requests.
      expect(server.sockets.map((socket) => socket.url)).toEqual(["ws://localhost:3000/ws"]);
      for (const call of server.fetchCalls.filter((item) => item.path !== "/api/auth/session")) {
        expect(call.url).not.toContain(server.token);
        expect(JSON.stringify(call.headers)).not.toContain(server.token);
        expect(JSON.stringify(call.body ?? null)).not.toContain(server.token);
      }
      for (const frame of server.frames) {
        expect(JSON.stringify(frame.request)).not.toContain(server.token);
      }
      // Not kept by the page either.
      expect(document.documentElement.outerHTML).not.toContain(server.token);
      expect(JSON.stringify({ ...window.localStorage })).not.toContain(server.token);
      expect(JSON.stringify({ ...window.sessionStorage })).not.toContain(server.token);
    } finally {
      act(() => workbench.unmount());
      container.remove();
    }
  });

  it("scrubs a ?token= link from the address bar and never sends that token anywhere", async () => {
    const server = new FakeServe();
    server.respond = fixtureSession().respond;
    const transport = new WebSocketTransport({
      fetch: server.fetch,
      WebSocket: server.WebSocket,
      reconnect: false,
    });
    const replaceState = vi.spyOn(window.history, "replaceState");
    // Even the right token: the request for this page already put it in the server's logs.
    window.history.pushState(null, "", `/?token=${server.token}&tab=data#results`);
    const container = document.createElement("div");
    document.body.append(container);

    let workbench!: ReturnType<typeof boot>;
    await act(async () => {
      workbench = boot(container, transport);
    });
    try {
      // Scrubbed synchronously, before the first request, keeping the rest of the URL.
      expect(replaceState).toHaveBeenCalledTimes(1);
      expect(replaceState.mock.calls[0][2]).toBe("/?tab=data#results");
      expect(window.location.search).toBe("?tab=data");
      expect(window.location.hash).toBe("#results");
      expect(window.location.href).not.toContain("token");

      // Not signed in with it: the form asks for the token.
      expect(await screen.findByTestId(TESTIDS.loginModal)).toBeInTheDocument();
      expect(status()).toHaveAttribute("data-state", "unauthenticated");
      expect(queryId(TESTIDS.loginError)).toBeNull();
      expect(server.hasCookie).toBe(false);

      // Never exchanged, and never sent in any other request either.
      expect(server.fetchCalls.filter((call) => call.path === "/api/auth/session")).toHaveLength(0);
      expect(server.fetchCalls.length).toBeGreaterThan(0);
      for (const call of server.fetchCalls) {
        expect(call.url).not.toContain(server.token);
        expect(JSON.stringify(call.headers)).not.toContain(server.token);
        expect(JSON.stringify(call.body ?? null)).not.toContain(server.token);
      }
      expect(server.sockets).toHaveLength(0);
      expect(document.documentElement.outerHTML).not.toContain(server.token);
      expect(JSON.stringify({ ...window.localStorage })).not.toContain(server.token);
      expect(JSON.stringify({ ...window.sessionStorage })).not.toContain(server.token);

      // Typed into the form, the token works as ever.
      fireEvent.change(byId(TESTIDS.tokenInput), { target: { value: server.token } });
      await act(async () => {
        fireEvent.click(byId(TESTIDS.loginSubmit));
      });
      await connected();
      expect(server.fetchCalls.filter((call) => call.path === "/api/auth/session")).toHaveLength(1);
    } finally {
      act(() => workbench.unmount());
      container.remove();
    }
  });

  it("falls back to the sign-in form when the link's token is stale", async () => {
    const server = new FakeServe();
    const transport = new WebSocketTransport({
      fetch: server.fetch,
      WebSocket: server.WebSocket,
      reconnect: false,
    });
    window.history.pushState(null, "", "/#token=stale-token-from-an-old-launch");
    const container = document.createElement("div");
    document.body.append(container);
    let workbench!: ReturnType<typeof boot>;
    await act(async () => {
      workbench = boot(container, transport);
    });
    try {
      expect(window.location.search).toBe("");
      expect(window.location.hash).toBe("");
      expect(await screen.findByTestId(TESTIDS.loginModal)).toBeInTheDocument();
      expect(byId(TESTIDS.loginError)).toHaveTextContent("not accepted");
      expect(server.sockets).toHaveLength(0);
    } finally {
      act(() => workbench.unmount());
      container.remove();
    }
  });
});

describe("the workbench", () => {
  it("lays out the four panes with their controls", async () => {
    await mount();
    for (const id of [
      TESTIDS.editorPane,
      TESTIDS.doEditor,
      TESTIDS.doEditorContent,
      TESTIDS.resultsPane,
      TESTIDS.dataBrowser,
      TESTIDS.inspector,
      TESTIDS.runButton,
      TESTIDS.runFileButton,
      TESTIDS.cancelButton,
      TESTIDS.saveButton,
      TESTIDS.newFileButton,
      TESTIDS.fileBrowserToggle,
      TESTIDS.commandInput,
      TESTIDS.commandSubmit,
      TESTIDS.clearResults,
      TESTIDS.themeToggle,
      TESTIDS.valueLabelToggle,
      TESTIDS.esampleToggle,
      TESTIDS.gotoRowInput,
      TESTIDS.inspectorTabVariables,
      TESTIDS.inspectorTabReturns,
      TESTIDS.inspectorTabMacros,
      TESTIDS.inspectorTabModels,
      TESTIDS.inspectorTabHistory,
      TESTIDS.inspectorPanel,
    ]) {
      expect(byId(id), id).toBeInTheDocument();
    }
    // Landmarks are named for assistive technology.
    expect(screen.getByRole("region", { name: "Do-file editor" })).toBe(byId(TESTIDS.editorPane));
    expect(screen.getByRole("region", { name: "Results" })).toBe(byId(TESTIDS.resultsPane));
    expect(screen.getByRole("region", { name: "Data browser" })).toBe(byId(TESTIDS.dataBrowser));
    expect(screen.getByRole("complementary", { name: "State inspector" })).toBe(
      byId(TESTIDS.inspector),
    );

    expect(byId(TESTIDS.runButton)).toBeEnabled();
    expect(byId(TESTIDS.runFileButton)).toBeEnabled();
    expect(byId(TESTIDS.cancelButton)).toBeDisabled();
    expect(byId(TESTIDS.workspaceName)).toHaveTextContent("project");
    expect(byId(TESTIDS.editorFileName)).toHaveTextContent("untitled.do");
    expect(byId(TESTIDS.datasetShape)).toHaveTextContent("3 obs × 3 vars");
    expect(byId(TESTIDS.datasetShape)).toHaveAttribute("data-obs", "3");
    // No estimates yet, so there is no sample to highlight.
    expect(byId(TESTIDS.esampleToggle)).toBeDisabled();
    expect(byId(TESTIDS.valueLabelToggle)).toHaveAttribute("aria-pressed", "true");

    // The inspector opens on the variables of the dataset in memory.
    expect(byId(TESTIDS.inspectorTabVariables)).toHaveAttribute("aria-selected", "true");
    expect(
      screen.getAllByTestId(TESTIDS.variableRow).map((row) => row.getAttribute("data-var")),
    ).toEqual(["grp", "income", "name"]);
    expect(byId(TESTIDS.inspectorPanel)).toHaveTextContent("Household income");
  });

  it("runs commands into the results stream and reports Stata errors with r(#)", async () => {
    const { script } = await mount();
    await typeCommand("display 1+1");
    await settledEntries(1);
    expect(script.calls("session.eval")[0].params).toEqual({ code: "display 1+1" });
    expect(lastEntry()).toHaveAttribute("data-status", "ok");
    expect(within(lastEntry()).getByTestId(TESTIDS.streamCommand)).toHaveTextContent(". display 1+1");
    expect(within(lastEntry()).getByTestId(TESTIDS.streamOutput)).toHaveTextContent("2");
    expect(byId(TESTIDS.commandInput)).toHaveValue("");

    await typeCommand("nosuchcommand");
    await settledEntries(2);
    expect(lastEntry()).toHaveAttribute("data-status", "error");
    expect(lastEntry()).toHaveAttribute("data-rc", "199");
    const error = within(lastEntry()).getByTestId(TESTIDS.streamError);
    expect(error).toHaveAttribute("role", "alert");
    expect(error).toHaveTextContent("r(199)");
    // An icon as well as colour.
    expect(error.querySelector("svg")).not.toBeNull();
    // A Stata error is a result, not an application error.
    expect(queryId(TESTIDS.errorBanner)).toBeNull();

    // History: newest command back on the prompt with the arrow keys.
    fireEvent.keyDown(byId(TESTIDS.commandInput), { key: "ArrowUp" });
    expect(byId(TESTIDS.commandInput)).toHaveValue("nosuchcommand");
    fireEvent.keyDown(byId(TESTIDS.commandInput), { key: "ArrowUp" });
    expect(byId(TESTIDS.commandInput)).toHaveValue("display 1+1");
    fireEvent.keyDown(byId(TESTIDS.commandInput), { key: "ArrowDown" });
    fireEvent.keyDown(byId(TESTIDS.commandInput), { key: "ArrowDown" });
    expect(byId(TESTIDS.commandInput)).toHaveValue("");

    fireEvent.click(byId(TESTIDS.clearResults));
    expect(entries()).toHaveLength(0);
    expect(byId(TESTIDS.resultsPane)).toHaveTextContent("Results appear here");
  });

  it("shows estimates as a regression card and graphs as a plot card", async () => {
    const script = fixtureSession();
    let estimated = false;
    script.on("session.eval", (params) => {
      const code = String(params.code);
      if (code.startsWith("regress")) {
        estimated = true;
        return execResult({ output: "", estimation_changed: true, estimation_card: fixtureCard(2) });
      }
      if (code.startsWith("histogram")) return execResult({ output: "", plots_added: ["plot-1"] });
      return execResult();
    });
    script.on("dataset.meta", () => ({
      ...fixtureResult<DatasetMeta>("dataset_meta.json", "meta"),
      has_esample: estimated,
      estimation_generation: estimated ? 2 : 0,
    }));
    await mount(script);

    await typeCommand("regress y x");
    await settledEntries(1);
    const card = await screen.findByTestId(TESTIDS.regressionCard);
    expect(card).toHaveAttribute("data-active", "true");
    expect(within(card).getAllByTestId(TESTIDS.coefficientRow)).toHaveLength(2);
    expect(within(card).getByTestId(TESTIDS.fitStats)).toHaveTextContent("Observations");
    for (const id of [
      TESTIDS.copyLatexButton,
      TESTIDS.copyMarkdownButton,
      TESTIDS.copyCsvButton,
      TESTIDS.exportPreviewToggle,
      TESTIDS.highlightEsampleButton,
    ]) {
      expect(within(card).getByTestId(id), id).toBeEnabled();
    }

    // One click on the card marks the estimation sample in the data browser.
    await waitFor(() => expect(byId(TESTIDS.esampleToggle)).toBeEnabled());
    expect(queryId(TESTIDS.esampleBadge)).toBeNull();
    fireEvent.click(within(card).getByTestId(TESTIDS.highlightEsampleButton));
    expect(byId(TESTIDS.esampleToggle)).toHaveAttribute("aria-pressed", "true");
    expect(byId(TESTIDS.esampleBadge)).toHaveTextContent("in e(sample)");
    expect(within(card).getByTestId(TESTIDS.highlightEsampleButton)).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    fireEvent.click(byId(TESTIDS.esampleToggle));
    expect(queryId(TESTIDS.esampleBadge)).toBeNull();

    await typeCommand("histogram x, bin(2)");
    await settledEntries(2);
    const plot = await screen.findByTestId(TESTIDS.plotCard);
    expect(plot).toHaveAttribute("data-plot-id", "plot-1");
    expect(within(plot).getByTestId(TESTIDS.plotCardSvg).querySelectorAll("g.rs-histogram rect")).toHaveLength(2);
    expect(within(plot).getByTestId(TESTIDS.downloadSvgButton)).toBeEnabled();
    expect(within(plot).getByTestId(TESTIDS.downloadPngButton)).toBeEnabled();
    expect(script.calls("plots.get").map((request) => request.params)).toEqual([{ id: "plot-1" }]);
  });

  it("pages a ten-million-row dataset over the wire, 200 rows at a time", async () => {
    giveGridAViewport();
    const variables = ["grp", "x1", "x2", "x3"];
    const loader = makePageLoader(variables, { missing: true });
    const script = fixtureSession();
    script.on("dataset.meta", () => syntheticMeta(variables, { missing: true, hasEsample: true }));
    script.on("dataset.page", (params) => loader.load(params));
    await mount(script);

    expect(byId(TESTIDS.datasetShape)).toHaveTextContent("10,000,000 obs × 4 vars");
    const row = (obs: number) =>
      screen
        .getAllByTestId(TESTIDS.dataRow)
        .find((item) => item.getAttribute("data-row") === String(obs));
    const cell = (obs: number, name: string) =>
      within(row(obs)!)
        .getAllByTestId(TESTIDS.dataCell)
        .find((item) => item.getAttribute("data-var") === name)!;
    const pages = () => script.calls("dataset.page").map((request) => request.params);

    await waitFor(() => expect(cell(1, "x1")).toHaveTextContent("1"));
    expect(pages()).toEqual([{ offset: 0, limit: 200 }]);
    expect(cell(1, "grp")).toHaveTextContent("L0");
    expect(within(cell(4, "grp")).getByTestId(TESTIDS.missingPill)).toHaveAttribute(
      "data-missing",
      ".a",
    );
    expect(screen.getAllByTestId(TESTIDS.sparkline).length).toBe(variables.length);
    expect(screen.getAllByTestId(TESTIDS.storageBadge)[0]).toHaveTextContent("byte");

    // Jump to the end: one more page, nothing in between.
    fireEvent.change(byId(TESTIDS.gotoRowInput), { target: { value: "9,999,995" } });
    fireEvent.submit(byId(TESTIDS.gotoRowInput).closest("form")!);
    await waitFor(() => expect(cell(SYNTHETIC_ROWS, "x1")).toHaveTextContent("9999999001"));
    expect(pages().at(-1)).toEqual({ offset: SYNTHETIC_ROWS - 200, limit: 200 });
    expect(pages()).toHaveLength(2);
    expect(screen.getAllByTestId(TESTIDS.dataRow).length).toBeLessThan(30);

    // One click from labels to the numbers behind them.
    fireEvent.click(byId(TESTIDS.valueLabelToggle));
    expect(byId(TESTIDS.valueLabelToggle)).toHaveAttribute("aria-pressed", "false");
    expect(byId(TESTIDS.valueLabelToggle)).toHaveTextContent("Values");
    await waitFor(() =>
      expect(pages().at(-1)).toEqual({
        offset: SYNTHETIC_ROWS - 200,
        limit: 200,
        value_labels: false,
      }),
    );
    expect(cell(SYNTHETIC_ROWS, "grp")).toHaveAttribute("data-kind", "number");

    // And the estimation sample.
    fireEvent.click(byId(TESTIDS.esampleToggle));
    await waitFor(() => expect(row(SYNTHETIC_ROWS - 1)).toHaveAttribute("data-esample", "true"));
    expect(row(SYNTHETIC_ROWS)).toHaveAttribute("data-esample", "false");
    expect(pages().at(-1)).toEqual({
      offset: SYNTHETIC_ROWS - 200,
      limit: 200,
      value_labels: false,
      esample: true,
    });
    for (const page of pages()) expect((page as { limit: number }).limit).toBeLessThanOrEqual(500);
  });

  it("opens a do-file from the workspace, runs a statement, then the file", async () => {
    const { script } = await mount();
    fireEvent.click(byId(TESTIDS.fileBrowserToggle));
    const browser = await screen.findByTestId(TESTIDS.fileBrowser);
    const fileEntry = (path: string) =>
      within(browser)
        .getAllByTestId(TESTIDS.fileEntry)
        .find((item) => item.getAttribute("data-path") === path)!;
    await waitFor(() => expect(fileEntry("analysis.do")).toBeInTheDocument());
    expect(fileEntry("data")).toHaveAttribute("data-kind", "dir");
    expect(fileEntry("analysis.do")).toHaveAttribute("data-kind", "do");
    expect(byId(TESTIDS.fileBreadcrumb)).toHaveAttribute("data-dir", ".");

    await act(async () => {
      fireEvent.click(fileEntry("analysis.do"));
    });
    await waitFor(() => expect(byId(TESTIDS.editorFileName)).toHaveAttribute("data-path", "analysis.do"));
    expect(queryId(TESTIDS.fileBrowser)).toBeNull();
    const content = byId(TESTIDS.doEditorContent);
    expect(content).toHaveAttribute("contenteditable", "true");
    expect(content).toHaveTextContent("display 2+2");
    expect(byId(TESTIDS.editorFileName)).toHaveAttribute("data-dirty", "false");

    // Run: the statement under the cursor goes to session.eval.
    await act(async () => {
      fireEvent.click(byId(TESTIDS.runButton));
    });
    await settledEntries(1);
    expect(script.calls("session.eval").at(-1)?.params).toEqual({ code: "display 2+2", selection: true });

    // Run file: the saved file goes to session.run_file.
    await act(async () => {
      fireEvent.click(byId(TESTIDS.runFileButton));
    });
    await settledEntries(2);
    expect(script.calls("session.run_file").at(-1)?.params).toEqual({ path: "analysis.do" });
    expect(within(lastEntry()).getByTestId(TESTIDS.streamCommand)).toHaveTextContent(
      '. do "analysis.do"',
    );
    expect(script.calls("files.write_do")).toHaveLength(0);
  });

  it("runs a do-file with Stata's own key: the selection, or else the whole file", async () => {
    const { script } = await mount();
    const view = () => EditorView.findFromDOM(byId(TESTIDS.doEditorContent))!;
    act(() => {
      const insert = "* setup\n\ndisplay 1\ndisplay 2\n";
      view().dispatch({ changes: { from: 0, to: view().state.doc.length, insert } });
    });
    const press = (init: KeyboardEventInit) =>
      act(async () => {
        const event = new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init });
        view().contentDOM.dispatchEvent(event);
        // Ctrl+D is the browser's bookmark key too.
        expect(event.defaultPrevented).toBe(true);
      });
    const select = (anchor: number, head = anchor) =>
      act(() => view().dispatch({ selection: { anchor, head } }));
    const settled = async (count: number) => {
      await settledEntries(count);
      await waitFor(() => expect(byId(TESTIDS.runButton)).toBeEnabled());
    };
    const ran = () => script.calls("session.eval").map((call) => call.params);

    // On a comment, Run runs the command after it and goes on from there.
    select(0);
    await press({ key: "Enter", ctrlKey: true });
    await settled(1);
    await press({ key: "Enter", ctrlKey: true });
    await settled(2);
    expect(ran()).toEqual([
      { code: "display 1", selection: true },
      { code: "display 2", selection: true },
    ]);

    await press({ key: "d", ctrlKey: true });
    await settled(3);
    expect(ran().at(-1)).toEqual({ code: "* setup\n\ndisplay 1\ndisplay 2", selection: true });

    const from = view().state.doc.toString().indexOf("display 2");
    select(from, from + 9);
    await press({ key: "d", ctrlKey: true });
    await settled(4);
    expect(ran().at(-1)).toEqual({ code: "display 2", selection: true });
    expect(byId(TESTIDS.runFileButton)).toHaveAttribute(
      "title",
      "Run the whole do-file (Ctrl+Shift+Enter or Ctrl+D)",
    );

    // Behind the last command there is only the comment itself.
    act(() => view().dispatch({ changes: { from: view().state.doc.length, insert: "* end" } }));
    select(view().state.doc.length);
    await press({ key: "Enter", ctrlKey: true });
    await settled(5);
    expect(ran().at(-1)).toEqual({ code: "* end", selection: true });
  });

  it("marks the failing line in the editor", async () => {
    const { store } = await mount();
    await act(async () => {
      store.newDoc();
      store.setDocText("display 1\nnosuchcommand\n");
    });
    await act(async () => {
      await store.run("nosuchcommand", "editor", { firstLine: 1 });
    });
    await waitFor(() => expect(byId(TESTIDS.doEditor)).toHaveAttribute("data-error-lines", "2"));
    expect(byId(TESTIDS.editorPane)).toHaveTextContent("line 2:");
    expect(byId(TESTIDS.editorPane)).toHaveTextContent("r(199)");
  });

  it("saves an untitled do-file under a name", async () => {
    const { script } = await mount();
    fireEvent.click(byId(TESTIDS.saveButton));
    fireEvent.change(byId(TESTIDS.savePathInput), { target: { value: "sub/new" } });
    await act(async () => {
      fireEvent.click(byId(TESTIDS.savePathSubmit));
    });
    await waitFor(() => expect(byId(TESTIDS.editorFileName)).toHaveAttribute("data-path", "sub/new.do"));
    expect(script.calls("files.write_do")[0].params).toMatchObject({ path: "sub/new" });
    expect(queryId(TESTIDS.savePathInput)).toBeNull();
  });

  it("cancels a running command", async () => {
    const script = fixtureSession();
    const gate = deferred<ExecResult>();
    script.on("session.eval", () => gate.promise);
    script.on("session.cancel", interrupted(script));
    const { server } = await mount(script);

    expect(queryId(TESTIDS.runningIndicator)).toBeNull();
    await typeCommand("mata: while (1) { }");
    const indicator = await screen.findByTestId(TESTIDS.runningIndicator);
    expect(indicator).toHaveAttribute("role", "progressbar");
    expect(lastEntry()).toHaveAttribute("data-status", "running");
    // One command at a time; Cancel is now the control that works.
    expect(byId(TESTIDS.runButton)).toBeDisabled();
    expect(byId(TESTIDS.runFileButton)).toBeDisabled();
    expect(byId(TESTIDS.commandSubmit)).toBeDisabled();
    expect(byId(TESTIDS.cancelButton)).toBeEnabled();

    await act(async () => {
      fireEvent.click(byId(TESTIDS.cancelButton));
    });
    await waitFor(() => expect(script.calls("session.cancel")).toHaveLength(1));
    expect(byId(TESTIDS.cancelButton)).toHaveTextContent("Cancelling");
    expect(byId(TESTIDS.cancelButton)).toBeDisabled();
    // Out of band: over HTTP, not queued on the socket behind the eval.
    expect(
      server.frames.find((frame) => frame.request.method === "session.cancel")?.channel,
    ).toBe("http");

    await act(async () => {
      gate.resolve(fixtureResult<ExecResult>("session_cancel.json", "cancel_mata_infinite_loop"));
    });
    await waitFor(() => expect(lastEntry()).toHaveAttribute("data-status", "cancelled"));
    const note = within(lastEntry()).getByTestId(TESTIDS.streamError);
    expect(note).toHaveAttribute("data-cancelled", "true");
    expect(note).toHaveTextContent("--Break--");
    expect(note).toHaveTextContent("r(1)");
    expect(queryId(TESTIDS.runningIndicator)).toBeNull();
    expect(byId(TESTIDS.runButton)).toBeEnabled();
    expect(byId(TESTIDS.cancelButton)).toHaveTextContent("Cancel");
  });

  it("shows session state in the inspector tabs", async () => {
    const script = fixtureSession();
    const base = fixtureResult<InspectResult>("session_inspect.json", "inspect");
    script.on("session.inspect", () => ({
      ...base,
      e: {
        scalars: { N: 74, r2: 0.4127 },
        macros: { cmd: "regress", depvar: "price" },
        matrices: {
          b: {
            rows: 1,
            cols: 2,
            row_names: ["y1"],
            col_names: ["weight", "_cons"],
            values: [[2.044, -6.707]],
            truncated: false,
          },
        },
      },
      stored_estimates: ["m1", "m2"],
    }));
    await mount(script);
    const panel = () => byId(TESTIDS.inspectorPanel);
    const names = (id: string, store?: string) =>
      within(panel())
        .queryAllByTestId(id)
        .filter((item) => store === undefined || item.getAttribute("data-store") === store)
        .map((item) => item.getAttribute("data-name"));

    // r() and e(): scalars, macros, and matrices as grids.
    fireEvent.click(byId(TESTIDS.inspectorTabReturns));
    expect(panel()).toHaveAttribute("data-tab", "returns");
    expect(byId(TESTIDS.inspectorTabReturns)).toHaveAttribute("aria-selected", "true");
    expect(names(TESTIDS.returnScalar, "r")).toEqual(
      expect.arrayContaining(["N", "mean", "sd", "min", "max"]),
    );
    expect(names(TESTIDS.returnScalar, "e")).toEqual(["N", "r2"]);
    expect(names(TESTIDS.returnMacro, "e")).toEqual(["cmd", "depvar"]);
    expect(queryId(TESTIDS.matrixGrid)).toBeNull();
    const matrix = within(panel()).getByTestId(TESTIDS.returnMatrix);
    expect(matrix).toHaveAttribute("data-name", "b");
    fireEvent.click(matrix);
    const grid = byId(TESTIDS.matrixGrid);
    expect(grid).toHaveAttribute("data-rows", "1");
    expect(grid).toHaveAttribute("data-cols", "2");
    expect(within(grid).getAllByRole("columnheader").map((cell) => cell.textContent)).toEqual([
      "",
      "weight",
      "_cons",
    ]);
    expect(grid).toHaveTextContent("2.044");
    expect(grid).toHaveTextContent("-6.707");

    // Macros: globals, scalars, matrices (locals are not part of protocol 1.0).
    fireEvent.click(byId(TESTIDS.inspectorTabMacros));
    expect(names(TESTIDS.globalMacro)).toEqual(["g1"]);
    expect(panel()).toHaveTextContent("hello");
    expect(names(TESTIDS.returnScalar, "scalar")).toEqual(["s1", "s2", "s3"]);
    expect(panel()).toHaveTextContent(".b");

    fireEvent.click(byId(TESTIDS.inspectorTabModels));
    expect(names(TESTIDS.storedModel)).toEqual(["m1", "m2"]);

    // History: every command, re-usable from the prompt.
    fireEvent.click(byId(TESTIDS.inspectorTabHistory));
    expect(within(panel()).queryAllByTestId(TESTIDS.historyItem)).toHaveLength(0);
    await typeCommand("display 1+1");
    await settledEntries(1);
    await typeCommand("nosuchcommand");
    await settledEntries(2);
    const items = within(panel()).getAllByTestId(TESTIDS.historyItem);
    expect(items).toHaveLength(2);
    expect(items.map((item) => item.getAttribute("data-status")).sort()).toEqual(["error", "ok"]);
    const failed = items.find((item) => item.getAttribute("data-status") === "error")!;
    expect(failed).toHaveAttribute("data-rc", "199");
    expect(failed).toHaveTextContent("r(199)");
    fireEvent.click(items.find((item) => item.getAttribute("data-status") === "ok")!);
    expect(byId(TESTIDS.commandInput)).toHaveValue("display 1+1");

    // The tab strip is keyboard-operable.
    fireEvent.keyDown(byId(TESTIDS.inspectorTabHistory), { key: "Home" });
    expect(byId(TESTIDS.inspectorTabVariables)).toHaveAttribute("aria-selected", "true");
    fireEvent.keyDown(byId(TESTIDS.inspectorTabVariables), { key: "ArrowRight" });
    expect(byId(TESTIDS.inspectorTabReturns)).toHaveAttribute("aria-selected", "true");
    fireEvent.keyDown(byId(TESTIDS.inspectorTabReturns), { key: "ArrowLeft" });
    fireEvent.keyDown(byId(TESTIDS.inspectorTabVariables), { key: "ArrowLeft" });
    expect(byId(TESTIDS.inspectorTabHistory)).toHaveAttribute("aria-selected", "true");
  });

  it("filters the variable list", async () => {
    await mount();
    fireEvent.change(byId(TESTIDS.variableFilter), { target: { value: "inc" } });
    expect(
      screen.getAllByTestId(TESTIDS.variableRow).map((row) => row.getAttribute("data-var")),
    ).toEqual(["income"]);
    // Labels are searched too.
    fireEvent.change(byId(TESTIDS.variableFilter), { target: { value: "household" } });
    expect(screen.getAllByTestId(TESTIDS.variableRow)).toHaveLength(1);
    fireEvent.change(byId(TESTIDS.variableFilter), { target: { value: "zzz" } });
    expect(screen.queryAllByTestId(TESTIDS.variableRow)).toHaveLength(0);
  });

  it("shows application errors in a dismissible banner, with r(#) when there is one", async () => {
    const { store } = await mount();
    await act(async () => {
      await store.openDo("sub/none.do");
    });
    const banner = byId(TESTIDS.errorBanner);
    expect(banner).toHaveAttribute("role", "alert");
    expect(banner).toHaveAttribute("data-tone", "error");
    expect(banner).toHaveAttribute("data-rc", "601");
    expect(banner).toHaveTextContent("r(601)");
    expect(banner.querySelector("svg")).not.toBeNull();
    fireEvent.click(byId(TESTIDS.errorBannerDismiss));
    expect(queryId(TESTIDS.errorBanner)).toBeNull();
  });

  it("says when the connection drops and when it is back", async () => {
    const { server } = await mount();
    server.wsUp = false;
    server.httpUp = false;
    await act(async () => {
      server.dropSockets();
    });
    await waitFor(() => expect(status()).toHaveAttribute("data-state", "reconnecting"));
    expect(status()).toHaveTextContent("Reconnecting");
    expect(status()).not.toHaveClass("sr-only");
    expect(byId(TESTIDS.runButton)).toBeDisabled();

    server.wsUp = true;
    server.httpUp = true;
    await connected();
    expect(byId(TESTIDS.runButton)).toBeEnabled();
    expect(queryId(TESTIDS.loginModal)).toBeNull();
  });

  it("falls back to HTTP polling when WebSockets are blocked", async () => {
    const workbench = createWorkbench();
    workbench.server.wsUp = false;
    render(<App store={workbench.store} />);
    await act(async () => {
      await workbench.store.start(workbench.server.token);
    });
    await connected();
    expect(status()).toHaveAttribute("data-channel", "http");
    await typeCommand("display 1+1");
    await settledEntries(1);
    expect(lastEntry()).toHaveAttribute("data-status", "ok");
    expect(
      workbench.server.frames.find((frame) => frame.request.method === "session.eval")?.channel,
    ).toBe("http");
  });

  it("toggles between light and dark theme and remembers the choice", async () => {
    await mount();
    const toggle = byId(TESTIDS.themeToggle);
    expect(toggle).toHaveAttribute("data-theme-choice", "system");
    expect(toggle).toHaveAttribute("data-theme-resolved", "light");
    expect(document.documentElement).not.toHaveAttribute("data-theme");
    fireEvent.click(toggle);
    expect(toggle).toHaveAttribute("data-theme-choice", "dark");
    expect(toggle).toHaveAttribute("data-theme-resolved", "dark");
    expect(document.documentElement).toHaveAttribute("data-theme", "dark");
    expect(window.localStorage.getItem("rustata:theme")).toBe('"dark"');
    fireEvent.click(toggle);
    expect(toggle).toHaveAttribute("data-theme-choice", "light");
    expect(toggle).toHaveAttribute("data-theme-resolved", "light");
    expect(document.documentElement).toHaveAttribute("data-theme", "light");
    expect(window.localStorage.getItem("rustata:theme")).toBe('"light"');
  });

  it("collapses the data browser and brings it back for e(sample)", async () => {
    const script = fixtureSession();
    script.on("dataset.meta", () => ({
      ...fixtureResult<DatasetMeta>("dataset_meta.json", "meta"),
      has_esample: true,
      estimation_generation: 1,
    }));
    const { store } = await mount(script);
    const pane = byId(TESTIDS.dataBrowser);
    expect(pane).toHaveAttribute("data-collapsed", "false");
    fireEvent.click(within(pane).getByRole("button", { name: "Hide the data browser" }));
    expect(pane).toHaveAttribute("data-collapsed", "true");
    expect(queryId(TESTIDS.dataGridScroller)).toBeNull();
    // Still says what is in memory.
    expect(byId(TESTIDS.datasetShape)).toHaveTextContent("3 obs × 3 vars");

    act(() => store.setEsampleHighlight(true, true));
    await waitFor(() => expect(pane).toHaveAttribute("data-collapsed", "false"));
    expect(byId(TESTIDS.esampleBadge)).toBeInTheDocument();
  });

  it("opens the data browser for browse, at the rows the command names", async () => {
    giveGridAViewport();
    const variables = ["grp", "x1"];
    const loader = makePageLoader(variables, { nObs: 5000 });
    const script = fixtureSession();
    script.on("dataset.meta", () => syntheticMeta(variables, { nObs: 5000 }));
    script.on("dataset.page", (params) => loader.load(params));
    script.on("session.eval", () =>
      execResult({
        windows: [{ window: "data", variable: "x1", observation: 1200, value_labels: true }],
      }),
    );
    await mount(script);
    const pane = byId(TESTIDS.dataBrowser);
    fireEvent.click(within(pane).getByRole("button", { name: "Hide the data browser" }));
    expect(queryId(TESTIDS.dataGridScroller)).toBeNull();

    await typeCommand("browse x1 in 1200/1210");
    await settledEntries(1);
    await waitFor(() => expect(byId(TESTIDS.dataGrid)).toHaveAttribute("data-first-row", "1200"));
    expect(pane).toHaveAttribute("data-collapsed", "false");
    expect(byId(TESTIDS.gotoRowInput)).toHaveValue("1200");
    const grid = byId(TESTIDS.dataGridScroller);
    expect(grid).toHaveFocus();
    expect(grid).toHaveAccessibleDescription(/^At x1\. At observation 1,200\. Type a command/);
    const marked = [...grid.querySelectorAll("[aria-current]")];
    expect(marked.map((element) => element.textContent)).toEqual([
      expect.stringMatching(/^x1/),
      "1,200",
    ]);

    // What is typed next is a command, as it was before the grid had the keyboard.
    fireEvent.keyDown(grid, { key: "s" });
    const command = byId(TESTIDS.commandInput);
    expect(command).toHaveFocus();
    expect(command).toHaveValue("s");
    grid.focus();
    for (const key of ["Shift", "F5", "Tab", " "]) fireEvent.keyDown(grid, { key });
    fireEvent.keyDown(grid, { key: "c", ctrlKey: true });
    expect(grid).toHaveFocus();
    // Escape goes there too and leaves what is selected in it.
    fireEvent.change(command, { target: { value: "summarize x1" } });
    (command as HTMLTextAreaElement).setSelectionRange(0, 12);
    fireEvent.select(command);
    grid.focus();
    fireEvent.keyDown(grid, { key: "Escape" });
    expect(command).toHaveFocus();
    expect(command).toHaveValue("summarize x1");

    // A `browse` that names nothing ends the marks and stays at the row.
    const show = (observation: number | null) => () =>
      execResult({
        windows: [{ window: "data", variable: null, observation, value_labels: true }],
      });
    script.on("session.eval", show(null));
    await typeCommand("browse");
    await settledEntries(2);
    await waitFor(() => expect(byId(TESTIDS.gotoRowInput)).toHaveValue(""));
    expect(grid.querySelectorAll("[aria-current]")).toHaveLength(0);
    expect(byId(TESTIDS.dataGrid)).toHaveAttribute("data-first-row", "1200");
    // Nor is a row marked that the same run dropped again.
    script.on("session.eval", show(5001));
    await typeCommand("run.do");
    await settledEntries(3);
    expect(grid).toHaveAccessibleDescription(/^Type a command/);
    expect(byId(TESTIDS.gotoRowInput)).toHaveValue("");
  });

  it("offers to open a dataset when none is in memory", async () => {
    const script = fixtureSession();
    script.on("dataset.meta", () => ({
      ...fixtureResult<DatasetMeta>("dataset_meta.json", "meta"),
      n_obs: 0,
      n_vars: 0,
      variables: [],
    }));
    await mount(script);
    const pane = byId(TESTIDS.dataBrowser);
    expect(pane).toHaveTextContent("No data in memory");
    fireEvent.click(within(pane).getByRole("button", { name: "Open Dataset…" }));
    expect(await screen.findByTestId(TESTIDS.fileBrowser)).toBeInTheDocument();
  });
});
