import { afterEach, expect, it, vi } from "vitest";

import { connectedWorkbench, disposeWorkbenches } from "../test/workbench";

afterEach(() => {
  disposeWorkbenches();
});

const LINES = "preserve\nkeep if x < 4\nsummarize x";

it("marks what runs from the editor, and only that, as a selection", async () => {
  const { store, script } = await connectedWorkbench();
  const sent = () => script.calls("session.eval").map((call) => call.params);

  await store.run(LINES, "editor", { firstLine: 3 });
  await store.run(LINES, "console");
  expect(sent()).toEqual([{ code: LINES, selection: true }, { code: LINES }]);
});

it("runs a do-file that was never saved as a selection, and a saved one as a file", async () => {
  const { store, script } = await connectedWorkbench();
  store.setDocText(LINES);
  await store.runDocument();
  expect(script.calls("session.eval").at(-1)?.params).toEqual({ code: LINES, selection: true });
  expect(script.calls("session.run_file")).toHaveLength(0);

  await store.saveDoc("lines.do");
  await vi.waitFor(() => expect(store.getState().doc.path).not.toBeNull());
  store.setDocText(`${LINES}\ndisplay 1`);
  await store.runDocument();
  expect(script.calls("session.eval")).toHaveLength(1);
  expect(script.calls("session.run_file")).toHaveLength(1);
});
