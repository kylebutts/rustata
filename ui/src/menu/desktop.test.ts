/**
 * The store's half of the native-menu wiring, over the real `TauriIpcTransport`: what it reports
 * with `rustata_menu_state`, and what the `rustata://menu-action` items it owns do.
 */

import { afterEach, describe, expect, it, vi } from "vitest";

import type { MenuState } from "../protocol/transport";
import type { DatasetMeta, ExecResult, InspectResult } from "../protocol/types";
import { flush } from "../test/fakeServe";
import {
  deferred,
  execResult,
  fixtureResult,
  fixtureSession,
  interrupted,
} from "../test/session";
import {
  connectedDesktopWorkbench,
  createDesktopWorkbench,
  createWorkbench,
  disposeWorkbenches,
  settled,
  type DesktopWorkbench,
} from "../test/workbench";
import { MENU_ACTIONS } from "./actions";
import { menuStateOf } from "./state";

afterEach(() => {
  disposeWorkbenches();
});

/** The newest report, once the ones in flight have landed. */
async function reported(desk: DesktopWorkbench): Promise<MenuState | undefined> {
  await flush(2);
  return desk.menuStates().at(-1);
}

const reportCount = (desk: DesktopWorkbench) =>
  desk.tauri.invocations.filter((call) => call.command === "rustata_menu_state").length;

/** A session with estimation results and their sample in memory. */
function estimatedSession() {
  const script = fixtureSession();
  const inspect = fixtureResult<InspectResult>("session_inspect.json", "inspect");
  script.on("session.inspect", () => ({
    ...inspect,
    e: { scalars: { N: 74 }, macros: { cmd: "regress", depvar: "price" }, matrices: {} },
    has_esample: true,
    estimation_generation: 1,
  }));
  script.on("dataset.meta", () => ({
    ...fixtureResult<DatasetMeta>("dataset_meta.json", "meta"),
    has_esample: true,
    estimation_generation: 1,
  }));
  return script;
}

describe("rustata_menu_state from the store", () => {
  it("reports the state of a freshly connected workbench", async () => {
    const desk = await connectedDesktopWorkbench();
    // Nothing is reported before the app says which theme is chosen.
    expect(reportCount(desk)).toBe(0);

    desk.store.setMenuTheme("system");
    expect(await reported(desk)).toEqual({
      connected: true,
      running: false,
      // The starter do-file has no name yet, so there is something to save.
      canSave: true,
      unsaved: false,
      dataChanged: true,
      docEmpty: false,
      hasEstimates: false,
      hasEsample: false,
      valueLabels: true,
      esampleHighlight: false,
      theme: "system",
    });
    expect(desk.tauri.invocations.at(-1)).toEqual({
      command: "rustata_menu_state",
      args: { state: desk.menuStates().at(-1) },
    });
  });

  it("reports before the connection is up, and again once it is", async () => {
    const desk = createDesktopWorkbench();
    desk.store.setMenuTheme("light");
    expect(await reported(desk)).toMatchObject({ connected: false, running: false, theme: "light" });

    await desk.store.start();
    await settled(desk);
    expect(await reported(desk)).toMatchObject({ connected: true, theme: "light" });
  });

  it("follows the do-file: unnamed, empty, saved, edited", async () => {
    const desk = await connectedDesktopWorkbench();
    desk.store.setMenuTheme("system");

    desk.store.setDocText("   \n");
    expect(await reported(desk)).toMatchObject({ canSave: true, unsaved: true });

    await desk.store.openDo("analysis.do", { discard: true });
    expect(await reported(desk)).toMatchObject({ canSave: false, unsaved: false });

    desk.store.setDocText("display 2+2\ndisplay 3\n");
    expect(await reported(desk)).toMatchObject({ canSave: true, unsaved: true });

    expect(await desk.store.saveDoc()).toBe(true);
    expect(await reported(desk)).toMatchObject({ canSave: false, docEmpty: false });

    desk.store.newDoc();
    expect(await reported(desk)).toMatchObject({ canSave: true, unsaved: false, docEmpty: true });
  });

  it("follows a running command", async () => {
    const script = fixtureSession();
    const gate = deferred<ExecResult>();
    script.on("session.eval", () => gate.promise);
    const desk = await connectedDesktopWorkbench(script);
    desk.store.setMenuTheme("system");

    const run = desk.store.run("sleep 1000", "console");
    expect(await reported(desk)).toMatchObject({ connected: true, running: true });

    gate.resolve(execResult());
    await run;
    expect(await reported(desk)).toMatchObject({ running: false });
  });

  it("follows estimation results, the e(sample) highlight, value labels and the theme", async () => {
    const desk = await connectedDesktopWorkbench(estimatedSession());
    desk.store.setMenuTheme("dark");
    expect(await reported(desk)).toMatchObject({
      hasEstimates: true,
      hasEsample: true,
      valueLabels: true,
      esampleHighlight: false,
      theme: "dark",
    });

    desk.store.setEsampleHighlight(true);
    desk.store.setValueLabels(false);
    expect(await reported(desk)).toMatchObject({ valueLabels: false, esampleHighlight: true });

    desk.store.setMenuTheme("light");
    expect(await reported(desk)).toMatchObject({ theme: "light", esampleHighlight: true });
  });

  it("derives every field from workbench state", async () => {
    const desk = await connectedDesktopWorkbench(estimatedSession());
    const state = desk.store.getState();
    expect(menuStateOf(state, "system")).toEqual({
      connected: true,
      running: false,
      canSave: true,
      unsaved: false,
      dataChanged: true,
      docEmpty: false,
      hasEstimates: true,
      hasEsample: true,
      valueLabels: true,
      esampleHighlight: false,
      theme: "system",
    });
    // An e() without e(cmd) has nothing `estimation.export` could turn into a table.
    const noCommand = { ...state.inspect!, e: { scalars: { N: 1 }, macros: {}, matrices: {} } };
    expect(menuStateOf({ ...state, inspect: noCommand }, "system").hasEstimates).toBe(false);
    expect(menuStateOf({ ...state, inspect: null, meta: null }, "dark")).toMatchObject({
      dataChanged: false,
      hasEstimates: false,
      hasEsample: false,
      theme: "dark",
    });
    expect(
      menuStateOf(
        { ...state, connection: { state: "reconnecting", attempt: 1 }, running: state.running },
        "system",
      ).connected,
    ).toBe(false);
  });

  it("reports only when something the menu shows has changed", async () => {
    const desk = await connectedDesktopWorkbench();
    desk.store.setMenuTheme("system");
    await flush(2);
    desk.store.setDocText("display\n");
    await flush(2);
    const before = reportCount(desk);

    desk.store.setInspectorTab("history");
    desk.store.setConsoleDraft("display 1");
    desk.store.setFilesOpen(true);
    desk.store.setDocText("display 1\n");
    desk.store.setMenuTheme("system");
    await desk.store.refresh();
    await flush(2);
    expect(reportCount(desk)).toBe(before);

    desk.store.setValueLabels(false);
    await flush(2);
    expect(reportCount(desk)).toBe(before + 1);
  });

  it("keeps working with a shell that has no rustata_menu_state command", async () => {
    const desk = createDesktopWorkbench();
    desk.tauri.menuStateCommand = "missing";
    await desk.store.start();
    await settled(desk);
    desk.store.setMenuTheme("system");
    await flush(2);
    expect(reportCount(desk)).toBe(1);

    desk.store.setValueLabels(false);
    await desk.store.run("display 1+1", "console");
    await flush(2);
    // Asked once, refused, never asked again; and nobody was told about it.
    expect(reportCount(desk)).toBe(1);
    expect(desk.store.getState().banner).toBeNull();
    expect(desk.store.getState().entries.at(-1)).toMatchObject({ status: "ok" });
  });

  it("is never invoked on the browser transport", async () => {
    const bench = createWorkbench();
    // The store sees the transport through the shared interface, where both are optional.
    expect(bench.store.transport.kind).toBe("websocket");
    expect(bench.store.transport.reportMenuState).toBeUndefined();
    expect(bench.store.transport.onMenuAction).toBeUndefined();

    await bench.store.start(bench.server.token);
    await settled(bench);
    bench.store.setMenuTheme("dark");
    bench.store.setValueLabels(false);
    await bench.store.run("display 1+1", "console");
    await flush(2);

    expect(bench.store.getState().banner).toBeNull();
    const sent = JSON.stringify([bench.server.fetchCalls, bench.server.frames]);
    expect(sent).not.toContain("menu_state");
    expect(sent).not.toContain("menu-action");
  });
});

describe("rustata://menu-action handled by the store", () => {
  it("run.file runs the whole do-file", async () => {
    const desk = await connectedDesktopWorkbench();
    desk.store.setDocText("display 1\ndisplay 2\n");
    desk.menu(MENU_ACTIONS.runFile);
    await vi.waitFor(() => expect(desk.script.calls("session.eval")).toHaveLength(1));
    expect(desk.script.calls("session.eval")[0].params).toEqual({
      code: "display 1\ndisplay 2",
      selection: true,
    });

    // A named do-file is saved and run as a file, exactly like the Run file button.
    await vi.waitFor(() => expect(desk.store.getState().running).toBeNull());
    await desk.store.openDo("analysis.do", { discard: true });
    desk.clock.now += 1_000;
    desk.menu(MENU_ACTIONS.runFile);
    await vi.waitFor(() => expect(desk.script.calls("session.run_file")).toHaveLength(1));
    expect(desk.script.calls("session.run_file")[0].params).toEqual({ path: "analysis.do" });
  });

  it("run.file does nothing for an empty do-file", async () => {
    const desk = await connectedDesktopWorkbench();
    desk.store.newDoc();
    desk.menu(MENU_ACTIONS.runFile);
    await flush(2);
    expect(desk.script.calls("session.eval")).toHaveLength(0);
    expect(desk.store.getState().entries).toHaveLength(0);
  });

  it("run.cancel interrupts the running command, and is ignored when nothing runs", async () => {
    const script = fixtureSession();
    const gate = deferred<ExecResult>();
    script.on("session.eval", () => gate.promise);
    script.on("session.cancel", interrupted(script));
    const desk = await connectedDesktopWorkbench(script);

    desk.menu(MENU_ACTIONS.runCancel);
    await flush(2);
    expect(script.calls("session.cancel")).toHaveLength(0);

    const run = desk.store.run("mata: while (1) { }", "console");
    await flush(1);
    desk.clock.now += 1_000;
    desk.menu(MENU_ACTIONS.runCancel);
    await vi.waitFor(() => expect(script.calls("session.cancel")).toHaveLength(1));
    expect(desk.store.getState().running?.cancelRequested).toBe(true);

    gate.resolve(fixtureResult<ExecResult>("session_cancel.json", "cancel_mata_infinite_loop"));
    await run;
    expect(desk.store.getState().entries.at(-1)).toMatchObject({ status: "cancelled", rc: 1 });
  });

  it("view.value_labels sets the checked state it is given, and toggles without one", async () => {
    const desk = await connectedDesktopWorkbench();
    const labels = () => desk.store.getState().valueLabels;
    expect(labels()).toBe(true);

    desk.menu(MENU_ACTIONS.viewValueLabels, false);
    expect(labels()).toBe(false);
    // The same state again is set, not toggled.
    desk.menu(MENU_ACTIONS.viewValueLabels, false);
    expect(labels()).toBe(false);
    desk.menu(MENU_ACTIONS.viewValueLabels, true);
    expect(labels()).toBe(true);

    desk.menu(MENU_ACTIONS.viewValueLabels);
    expect(labels()).toBe(false);
    desk.menu(MENU_ACTIONS.viewValueLabels);
    expect(labels()).toBe(true);
  });

  it("view.esample sets the highlight when there is an estimation sample", async () => {
    const desk = await connectedDesktopWorkbench(estimatedSession());
    desk.store.setMenuTheme("system");
    const highlight = () => desk.store.getState().esampleHighlight;

    desk.menu(MENU_ACTIONS.viewEsample, true);
    expect(highlight()).toBe(true);
    desk.menu(MENU_ACTIONS.viewEsample, true);
    expect(highlight()).toBe(true);
    expect(await reported(desk)).toMatchObject({ esampleHighlight: true });

    desk.menu(MENU_ACTIONS.viewEsample, false);
    expect(highlight()).toBe(false);
    desk.menu(MENU_ACTIONS.viewEsample);
    expect(highlight()).toBe(true);
  });

  it("view.esample without a sample stays off and puts the native check mark back", async () => {
    const desk = await connectedDesktopWorkbench();
    desk.store.setMenuTheme("system");
    await flush(2);
    const before = reportCount(desk);

    // The shell has already checked the item it was clicked on.
    desk.menu(MENU_ACTIONS.viewEsample, true);
    expect(desk.store.getState().esampleHighlight).toBe(false);
    expect(await reported(desk)).toMatchObject({ hasEsample: false, esampleHighlight: false });
    expect(reportCount(desk)).toBe(before + 1);
  });

  it("fires once when the key binding and the menu deliver one keystroke, and again after 250 ms", async () => {
    const desk = await connectedDesktopWorkbench();
    const evals = () => desk.script.calls("session.eval").length;

    // Ctrl+Shift+Enter: the editor's key binding, then the native accelerator 40 ms later.
    expect(desk.store.menuActions.dispatch(MENU_ACTIONS.runFile, "keymap")).toBe("handled");
    desk.clock.now += 40;
    desk.menu(MENU_ACTIONS.runFile);
    await vi.waitFor(() => expect(desk.store.getState().running).toBeNull());
    expect(evals()).toBe(1);
    expect(desk.store.getState().entries).toHaveLength(1);
    // A second delivery that got through would have been refused with this banner.
    expect(desk.store.getState().banner).toBeNull();

    desk.clock.now += 209;
    desk.menu(MENU_ACTIONS.runFile);
    await flush(2);
    expect(evals()).toBe(1);

    desk.clock.now += 1;
    desk.menu(MENU_ACTIONS.runFile);
    await vi.waitFor(() => expect(evals()).toBe(2));
    await vi.waitFor(() => expect(desk.store.getState().running).toBeNull());
    expect(desk.store.getState().entries).toHaveLength(2);
  });

  it("ignores ids it does not handle and payloads that are not actions", async () => {
    const desk = await connectedDesktopWorkbench();
    const before = desk.store.getState();
    for (const action of ["help.shortcuts", "file.open_dta", "view.theme", ""]) {
      desk.menu(action);
    }
    desk.tauri.emit("rustata://menu-action", null);
    desk.tauri.emit("rustata://menu-action", { checked: true });
    await flush(2);
    expect(desk.store.getState()).toBe(before);
    expect(desk.script.calls("session.eval")).toHaveLength(0);
  });

  it("stops listening when the store stops", async () => {
    const desk = await connectedDesktopWorkbench();
    desk.store.stop();
    desk.menu(MENU_ACTIONS.viewValueLabels, false);
    expect(desk.store.getState().valueLabels).toBe(true);
  });
});
