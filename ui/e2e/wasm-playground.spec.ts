import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { expect, test } from "@playwright/test";

import { TESTIDS } from "../src/testids";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const DIST_DIR = path.resolve(__dirname, "../dist");
const WASM_BIN = path.join(DIST_DIR, "wasm/rustata_wasm_bg.wasm");
const HAS_WASM = fs.existsSync(WASM_BIN);

const MIME: Record<string, string> = {
  ".html": "text/html; charset=utf-8",
  ".js": "application/javascript; charset=utf-8",
  ".mjs": "application/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".wasm": "application/wasm",
  ".svg": "image/svg+xml",
  ".json": "application/json; charset=utf-8",
  ".woff2": "font/woff2",
  ".png": "image/png",
};

function startStaticDistServer(): Promise<{ server: http.Server; baseUrl: string }> {
  return new Promise((resolve, reject) => {
    const server = http.createServer((req, res) => {
      const urlPath = (req.url ?? "/").split("?")[0];
      const rel = urlPath === "/" ? "index.html" : urlPath.replace(/^\/+/, "");
      const filePath = path.resolve(DIST_DIR, rel);
      if (!filePath.startsWith(DIST_DIR) || !fs.existsSync(filePath) || !fs.statSync(filePath).isFile()) {
        res.statusCode = 404;
        res.end("Not found");
        return;
      }
      const ext = path.extname(filePath).toLowerCase();
      res.setHeader("Content-Type", MIME[ext] ?? "application/octet-stream");
      fs.createReadStream(filePath).pipe(res);
    });
    server.on("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const addr = server.address();
      if (!addr || typeof addr === "string") {
        reject(new Error("failed to bind static server"));
        return;
      }
      resolve({ server, baseUrl: `http://127.0.0.1:${addr.port}` });
    });
  });
}

test.describe("Browser WASM Playground (real Web Worker +simd128)", () => {
  test.skip(
    !HAS_WASM && process.env.RUSTATA_REQUIRE_WASM_E2E !== "1",
    "WASM bundle not built in ui/dist/wasm (run ./scripts/build-wasm.sh && npm run build)",
  );

  let server: http.Server | null = null;
  let baseUrl = "";

  test.beforeAll(async () => {
    expect(HAS_WASM, `Missing ${WASM_BIN}; run ./scripts/build-wasm.sh && npm run build`).toBe(true);
    const started = await startStaticDistServer();
    server = started.server;
    baseUrl = started.baseUrl;
  });

  test.afterAll(async () => {
    if (server) {
      await new Promise<void>((resolve) => server!.close(() => resolve()));
      server = null;
    }
  });

  test("boots WASM worker, runs all 3 tutorials (OLS, reghdfe, ivreghdfe), imports/downloads files, and cancels live", async ({
    page,
  }) => {
    const pageErrors: string[] = [];
    const consoleErrors: string[] = [];
    page.on("pageerror", (err) => pageErrors.push(err.message));
    page.on("console", (msg) => {
      if (msg.type() === "error") consoleErrors.push(msg.text());
    });

    await page.goto(`${baseUrl}/?mode=wasm`);

    // 1. WASM worker boots cleanly: toolbar becomes enabled and redundant WASM/connection pills stay hidden.
    await expect(page.getByTestId(TESTIDS.fileBrowserToggle)).toBeEnabled({ timeout: 30_000 });
    await expect(page.getByTestId(TESTIDS.wasmImportButton)).toBeEnabled();
    await expect(page.getByTestId(TESTIDS.connectionStatus)).toHaveCount(0);

    // 2. Run Tutorial 1 (OLS + margins + twoway scatter + SVG/CSV export)
    await page
      .locator(`[data-testid="${TESTIDS.welcomeTutorialButton}"][data-path="01_ols_margins.do"]`)
      .click();
    await expect(page.getByTestId(TESTIDS.editorFileName)).toContainText("01_ols_margins.do");
    await page.getByTestId(TESTIDS.runFileButton).click();
    await expect(page.getByTestId(TESTIDS.streamEntry).last()).toHaveAttribute("data-status", "ok", {
      timeout: 30_000,
    });
    await expect(page.getByTestId(TESTIDS.regressionCard).last()).toContainText("Linear regression");
    await expect(page.getByTestId(TESTIDS.plotCardSvg).last()).toBeVisible();

    // 3. Open & Run Tutorial 2 (50-state x 24-year TWFE reghdfe + esttab CSV + coefplot)
    await page.getByTestId(TESTIDS.fileBrowserToggle).click();
    await page
      .locator(`[data-testid="${TESTIDS.fileEntry}"][data-path="02_panel_twfe_reghdfe.do"]`)
      .click();
    await expect(page.getByTestId(TESTIDS.editorFileName)).toContainText("02_panel_twfe_reghdfe.do");
    await page.getByTestId(TESTIDS.runFileButton).click();
    await expect(page.getByTestId(TESTIDS.streamEntry).last()).toHaveAttribute("data-status", "ok", {
      timeout: 30_000,
    });
    await expect(page.getByTestId(TESTIDS.regressionCard).last()).toContainText("did");
    await expect(page.getByTestId(TESTIDS.plotCardSvg).last()).toBeVisible();

    // Verify 1-click download of generated twfe_results.csv from FileBrowser.
    await page.getByTestId(TESTIDS.fileBrowserToggle).click();
    const downloadPromise = page.waitForEvent("download");
    await page
      .locator(`[data-testid="${TESTIDS.fileDownloadButton}"][data-path="twfe_results.csv"]`)
      .click();
    const download = await downloadPromise;
    expect(download.suggestedFilename()).toBe("twfe_results.csv");
    const dlPath = await download.path();
    expect(dlPath).toBeTruthy();
    const csvContent = fs.readFileSync(dlPath!, "utf8");
    expect(csvContent).toContain("did");

    // 4. Open & Run Tutorial 3 (2000-obs High-Dim FE IV ivreghdfe + save iv_panel.dta)
    await page
      .locator(`[data-testid="${TESTIDS.fileEntry}"][data-path="03_iv_ivreghdfe.do"]`)
      .click();
    await expect(page.getByTestId(TESTIDS.editorFileName)).toContainText("03_iv_ivreghdfe.do");
    await page.getByTestId(TESTIDS.runFileButton).click();
    await expect(page.getByTestId(TESTIDS.streamEntry).last()).toHaveAttribute("data-status", "ok", {
      timeout: 30_000,
    });
    await expect(page.getByTestId(TESTIDS.streamOutput).last()).toContainText("First-stage F");

    // 5. Import a local CSV file into MemoryFs via the file picker (a single CSV is imported at once)
    //    and run OLS on it.
    await page.getByTestId(TESTIDS.wasmFileInput).setInputFiles({
      name: "uploaded_panel.csv",
      mimeType: "text/csv",
      buffer: Buffer.from("x,y\n1,3\n2,5\n3,7\n4,9\n5,11\n"),
    });
    await expect(page.getByTestId(TESTIDS.datasetShape)).toContainText("5 obs × 2 vars", {
      timeout: 15_000,
    });

    await page.getByTestId(TESTIDS.fileBrowserToggle).click();
    await expect(
      page.locator(`[data-testid="${TESTIDS.fileEntry}"][data-path="uploaded_panel.csv"]`),
    ).toBeVisible();
    await page.getByTestId(TESTIDS.fileBrowserToggle).click();

    await page.getByTestId(TESTIDS.commandInput).fill("regress y x");
    await page.getByTestId(TESTIDS.commandSubmit).click();
    await expect(page.getByTestId(TESTIDS.streamEntry).last()).toHaveAttribute("data-status", "ok");
    await expect(page.getByTestId(TESTIDS.regressionCard).last()).toContainText("2.000");

    // 6. Live Cancel: run a long command (30s sleep), click Cancel, confirm immediate worker
    //    termination, clean restart, and virtual workspace file retention.
    await page.getByTestId(TESTIDS.commandInput).fill("sleep 30000");
    await page.getByTestId(TESTIDS.commandSubmit).click();
    await expect(page.getByTestId(TESTIDS.cancelButton)).toBeEnabled({ timeout: 5_000 });
    await page.getByTestId(TESTIDS.cancelButton).click();

    await expect(page.getByTestId(TESTIDS.streamEntry).last()).toHaveAttribute(
      "data-status",
      "cancelled",
      { timeout: 15_000 },
    );
    await expect(page.getByTestId(TESTIDS.fileBrowserToggle)).toBeEnabled({ timeout: 15_000 });
    await expect(page.getByTestId(TESTIDS.connectionStatus)).toHaveCount(0);

    // Confirm prior estimation (`regress`, N=5) AND dataset survived live Cancel!
    await page.getByTestId(TESTIDS.commandInput).fill('display "SURVIVED=" e(cmd) "_" e(N)');
    await page.getByTestId(TESTIDS.commandSubmit).click();
    await expect(page.getByTestId(TESTIDS.streamEntry).last()).toHaveAttribute("data-status", "ok");
    await expect(page.getByTestId(TESTIDS.streamOutput).last()).toContainText("SURVIVED=regress_5");
    await expect(page.getByTestId(TESTIDS.datasetShape)).toContainText("5 obs × 2 vars");

    // 7. Verify Excel export/import, saveold version(12), outfile/postfile rc 602, VFS fileexists/Mata,
    //    and workspace-rooted CSV import after `cd sub` inside real Chromium WASM!
    const verifyDo = [
      'export excel using "book.xlsx", firstrow(variables) replace',
      'import excel using "book.xlsx", firstrow clear',
      'saveold "old12.dta", version(12) nolabel replace',
      'dtaversion "old12.dta"',
      'local dv = r(version)',
      'capture outfile x using "uploaded_panel.csv"',
      'local ofrc = _rc',
      'capture postfile pf x using "old12.dta"',
      'local pfrc = _rc',
      'local sfe = fileexists("old12.dta")',
      'mata: st_numscalar("mfe", fileexists("old12.dta"))',
      'mkdir sub',
      'export delimited using "sub/uploaded_panel.csv" in 1/2, replace',
      'cd sub',
      'display "CHECKS=" `dv\' "_" `ofrc\' "_" `pfrc\' "_" `sfe\' "_" scalar(mfe)',
      "",
    ].join("\n");
    await page.getByTestId(TESTIDS.wasmFileInput).setInputFiles({
      name: "verify_vfs.do",
      mimeType: "text/plain",
      buffer: Buffer.from(verifyDo),
    });
    await expect(page.getByTestId(TESTIDS.editorFileName)).toContainText("verify_vfs.do");
    await page.getByTestId(TESTIDS.runFileButton).click();
    await expect(page.getByTestId(TESTIDS.streamEntry).last()).toHaveAttribute("data-status", "ok", {
      timeout: 30_000,
    });
    await expect(page.getByTestId(TESTIDS.streamOutput).last()).toContainText(
      "CHECKS=115_602_602_1_1",
    );

    // Clicking root uploaded_panel.csv from FileBrowser after `cd sub` MUST import root file (5 obs, not sub's 2 obs!)
    await page.getByTestId(TESTIDS.fileBrowserToggle).click();
    await page
      .locator(`[data-testid="${TESTIDS.fileEntry}"][data-path="uploaded_panel.csv"]`)
      .click();
    await expect(page.getByTestId(TESTIDS.datasetShape)).toContainText("5 obs × 2 vars");

    expect(pageErrors).toEqual([]);
    expect(consoleErrors).toEqual([]);
  });

  for (const [model, question] of [
    ["areg y x, absorb(id)", "predict double after, d"],
    // Without a matrix for them, the standard errors are missing.
    ["ereturn post b, noclear", "predict double after"],
  ]) {
    test(`keeps "${model}" and what follows it when a later command is cancelled`, async ({
      page,
    }) => {
      await page.goto(`${baseUrl}/?mode=wasm`);
      await expect(page.getByTestId(TESTIDS.fileBrowserToggle)).toBeEnabled({ timeout: 30_000 });
      const last = page.getByTestId(TESTIDS.streamEntry).last();
      const start = async (code: string) => {
        const before = await page.getByTestId(TESTIDS.streamEntry).count();
        await page.getByTestId(TESTIDS.commandInput).fill(code);
        await page.getByTestId(TESTIDS.commandInput).press("Enter");
        await expect(page.getByTestId(TESTIDS.streamEntry)).toHaveCount(before + 1);
      };
      const run = async (code: string) => {
        await start(code);
        await expect(last).toHaveAttribute("data-status", "ok");
      };
      for (const code of [
        "set obs 60",
        "generate id = ceil(_n/6)",
        "generate x = mod(7*_n, 11)",
        "generate y = x + id/3 + mod(_n, 5)",
        "regress y x",
        "matrix b = e(b)",
        model,
        "generate later = 1",
        question.replace("after", "before"),
      ]) {
        await run(code);
      }

      await start("sleep 30000");
      await page.getByTestId(TESTIDS.cancelButton).click();
      await expect(last).toHaveAttribute("data-status", "cancelled");
      await expect(page.getByTestId(TESTIDS.fileBrowserToggle)).toBeEnabled({ timeout: 15_000 });
      await expect(page.getByTestId(TESTIDS.errorBanner)).toHaveCount(0);

      await run(question);
      await run("count if after == before & before < . & later == 1");
      await expect(last.getByTestId(TESTIDS.streamOutput)).toContainText("60");
    });
  }

  for (const width of [1440, 390]) {
    test(`welcomes with its heading in view and explains a missing sysuse dataset at ${width}px`, async ({
      page,
    }) => {
      const pageErrors: string[] = [];
      page.on("pageerror", (err) => pageErrors.push(err.message));
      await page.setViewportSize({ width, height: 900 });
      await page.goto(`${baseUrl}/?mode=wasm`);
      await expect(page.getByTestId(TESTIDS.fileBrowserToggle)).toBeEnabled({ timeout: 30_000 });

      const hint = page.getByTestId(TESTIDS.sysuseHint);
      const last = page.getByTestId(TESTIDS.streamEntry).last();
      const runCommand = async (code: string, status: "ok" | "error") => {
        const before = await page.getByTestId(TESTIDS.streamEntry).count();
        await page.getByTestId(TESTIDS.commandInput).fill(code);
        await page.getByTestId(TESTIDS.commandInput).press("Enter");
        await expect(page.getByTestId(TESTIDS.streamEntry)).toHaveCount(before + 1);
        await expect(last).toHaveAttribute("data-status", status);
      };

      // 1. The welcome starts at its heading, also where it is taller than the pane.
      await expect(
        page.getByRole("heading", { name: "Run your do-files in your browser" }),
      ).toBeInViewport();

      // 2. The engine's error is untouched, and the hint under it says why.
      await runCommand("sysuse auto, clear", "error");
      const error = last.getByTestId(TESTIDS.streamError);
      await expect(error).toHaveAttribute("data-rc", "601");
      await expect(error).toContainText('file "auto.dta" not found');
      await expect(error).toContainText("r(601)");
      await expect(hint.getByRole("heading")).toHaveText("auto.dta isn’t included in Rustata");
      await expect(hint).toContainText("It comes with Stata.");
      const fits = await hint.evaluate((card) =>
        [card, ...card.querySelectorAll("button")].every(
          (element) =>
            element.scrollWidth <= element.clientWidth &&
            element.getBoundingClientRect().height >= 24 &&
            element.getBoundingClientRect().right <= card.getBoundingClientRect().right,
        ),
      );
      expect(fits).toBe(true);

      // 3. Its controls work from the keyboard: the files with their import, and a tutorial.
      await hint.getByTestId(TESTIDS.sysuseHintOpenDataset).focus();
      await page.keyboard.press("Enter");
      await expect(
        page.getByTestId(TESTIDS.fileBrowser).getByRole("button", { name: "Import" }),
      ).toBeVisible();
      await page.keyboard.press("Escape");
      await hint.getByTestId(TESTIDS.sysuseHintTutorial).first().focus();
      await page.keyboard.press("Enter");
      await expect(page.getByTestId(TESTIDS.editorFileName)).toContainText("01_ols_margins.do");

      // 4. A do-file that stops at sysuse is explained as well.
      await page.getByTestId(TESTIDS.wasmFileInput).setInputFiles({
        name: "table1.do",
        mimeType: "text/plain",
        buffer: Buffer.from("* Table 1\ndisplay 1\nqui sysuse nlsw88, clear\nsummarize wage\n"),
      });
      await expect(page.getByTestId(TESTIDS.editorFileName)).toContainText("table1.do");
      await page.getByTestId(TESTIDS.runFileButton).click();
      await expect(last.getByTestId(TESTIDS.streamCommand)).toContainText('do "table1.do"');
      await expect(last).toHaveAttribute("data-status", "error");
      await expect(last.getByRole("heading")).toHaveText("nlsw88.dta isn’t included in Rustata");

      // 5. Not on the r(601) of `use`, and not on the user's own dataset, whatever its name.
      await page.getByTestId(TESTIDS.clearResults).click();
      await runCommand("use auto, clear", "error");
      await expect(last.getByTestId(TESTIDS.streamError)).toHaveAttribute("data-rc", "601");
      await runCommand("set obs 3", "ok");
      await runCommand("generate mine = _n", "ok");
      await runCommand("save auto", "ok");
      await runCommand("sysuse auto, clear", "ok");
      await expect(page.getByTestId(TESTIDS.datasetShape)).toContainText("3 obs × 1 vars");
      await expect(hint).toHaveCount(0);

      expect(pageErrors).toEqual([]);
    });
  }

  for (const width of [1440, 390]) {
    test(`keeps a request private and links to the docket at ${width}px`, async ({ page }) => {
      const pageErrors: string[] = [];
      page.on("pageerror", (err) => pageErrors.push(err.message));
      await page.setViewportSize({ width, height: 900 });
      // A stand-in for the site's `/play` page: it answers each request with the next of `answers`.
      await page.route(`${baseUrl}/play`, (route) =>
        route.fulfill({
          contentType: "text/html; charset=utf-8",
          body: `<!doctype html><title>Host</title>
            <style>body{margin:0}iframe{border:0;display:block;width:100vw;height:100vh}</style>
            <script>
              const asked = [], answers = [];
              addEventListener("message", ({ data, source }) => {
                if (data.type === "rustata-embed:ready")
                  source.postMessage({ type: "rustata-embed:session", email: "reader@example.com",
                    capabilities: { catalogRequestsV1: true } }, location.origin);
                if (data.type !== "rustata-embed:catalog-request") return;
                asked.push(data);
                for (const result of answers.shift())
                  source.postMessage({ type: "rustata-embed:catalog-result", version: 1,
                    id: data.id, result }, location.origin);
              });
            </script>
            <iframe title="Workbench" src="/index.html?mode=wasm&embed=beta"></iframe>`,
        }),
      );
      await page.goto(`${baseUrl}/play`);
      const app = page.frameLocator("iframe");
      await expect(app.getByTestId(TESTIDS.fileBrowserToggle)).toBeEnabled({ timeout: 30_000 });
      await app.getByTestId(TESTIDS.commandInput).fill("newcmd y x");
      await app.getByTestId(TESTIDS.commandInput).press("Enter");
      const entry = app.getByTestId(TESTIDS.streamEntry).last();
      await expect(entry).toHaveAttribute("data-status", "error");

      const privacy = entry.getByText(
        "We keep your request with your account. Other visitors don’t see it.",
      );
      const send = entry.getByRole("button", { name: "Request native support for newcmd" });
      const reply = entry.getByRole("status");
      const docket = entry.getByRole("link", { name: "See the docket" });
      await expect(privacy).toBeVisible();
      await expect(docket).toHaveAttribute("href", "/packages#requests");

      // The old "upvoted" is ignored, and the answer behind it counts.
      for (const [answer, text] of [
        ["retry", "Your request didn’t go through. Try again."],
        ["denied", "We can’t take this request right now."],
        ["already_voted", "You’ve already asked for this."],
      ]) {
        await page.evaluate(`answers.push(["upvoted", "${answer}"])`);
        await send.focus();
        await page.keyboard.press("Enter");
        await expect(reply).toHaveText(text);
        await expect(docket).toBeVisible();
        const fits = await entry.evaluate((card) =>
          [...card.querySelectorAll("p, a, button, input")].every(
            (element) =>
              element.scrollWidth <= element.clientWidth + 1 &&
              element.getBoundingClientRect().right <= card.getBoundingClientRect().right,
          ),
        );
        expect(fits).toBe(true);
      }
      await expect(send).toHaveCount(0);
      await expect(privacy).toHaveCount(0);
      await expect(entry).not.toContainText(/\bvot(e|es|ed|ing)\b/i);
      expect(await page.evaluate("asked.map(({ kind, value }) => kind + ' ' + value)")).toEqual([
        "command newcmd",
        "command newcmd",
        "command newcmd",
      ]);
      expect(pageErrors).toEqual([]);
    });
  }

  test("says what to do about a do-file with the folders of a computer", async ({ page }) => {
    await page.goto(`${baseUrl}/?mode=wasm`);
    await expect(page.getByTestId(TESTIDS.fileBrowserToggle)).toBeEnabled({ timeout: 30_000 });
    const entries = page.getByTestId(TESTIDS.streamEntry);
    const run = async (code: string) => {
      const before = await entries.count();
      await page.getByTestId(TESTIDS.commandInput).fill(code);
      await page.getByTestId(TESTIDS.commandSubmit).click();
      await expect(entries).toHaveCount(before + 1);
      await expect(entries.last()).toHaveAttribute("data-status", "error");
      return entries.last().getByTestId(TESTIDS.hostPathHint);
    };
    for (const [code, path] of [
      ['cd "C:\\paper"', "C:/paper"],
      ['use "/Users/ann/paper/panel.dta", clear', "/Users/ann/paper/panel.dta"],
      ["do ~/paper/main.do", "~/paper/main.do"],
    ]) {
      await expect(await run(code), code).toHaveAttribute("data-path", path);
    }
    // A file that was not imported is only missing.
    await expect(await run("use panel.dta")).toHaveCount(0);

    const chooser = page.waitForEvent("filechooser");
    await page.getByTestId(TESTIDS.hostPathHintImport).last().click();
    await chooser;
  });

  test("starts the welcome at its heading after Clear and follows the results that come next", async ({
    page,
  }) => {
    // A window as low as a laptop's: the welcome does not fit in the pane.
    await page.setViewportSize({ width: 1366, height: 650 });
    await page.goto(`${baseUrl}/?mode=wasm`);
    await expect(page.getByTestId(TESTIDS.fileBrowserToggle)).toBeEnabled({ timeout: 30_000 });
    const heading = page.getByRole("heading", { name: "Run your do-files in your browser" });
    const entries = page.getByTestId(TESTIDS.streamEntry);
    const fillPane = async () => {
      for (let n = 1; n <= 8; n += 1) {
        await page.getByTestId(TESTIDS.commandInput).fill(`display ${n}`);
        await page.getByTestId(TESTIDS.commandInput).press("Enter");
        await expect(entries).toHaveCount(n);
        await expect(entries.last()).toHaveAttribute("data-status", "ok");
      }
      await expect(entries.last()).toBeInViewport();
      await expect(entries.first()).not.toBeInViewport();
    };
    await expect(heading).toBeInViewport();

    // The reader has gone down the welcome before running anything.
    await heading.hover();
    await page.mouse.wheel(0, 60);
    await expect(heading).toBeVisible();
    await fillPane();

    // The reader has gone up the stream before clearing it.
    await entries.last().hover();
    await page.mouse.wheel(0, -2_000);
    await expect(entries.first()).toBeInViewport();
    await page.getByTestId(TESTIDS.clearResults).click();
    await expect(heading).toBeInViewport();
    await fillPane();
  });

  for (const width of [1440, 390]) {
    test(`says in plain words that the engine crashed, and goes on, at ${width}px`, async ({ page }) => {
      await page.setViewportSize({ width, height: 844 });
      await page.goto(`${baseUrl}/?mode=wasm`);
      await expect(page.getByTestId(TESTIDS.wasmImportButton)).toBeEnabled({ timeout: 30_000 });
      const entries = page.getByTestId(TESTIDS.streamEntry);
      const run = async (code: string, status: string) => {
        const before = await entries.count();
        await page.getByTestId(TESTIDS.commandInput).fill(code);
        await page.getByTestId(TESTIDS.commandInput).press("Enter");
        await expect(entries).toHaveCount(before + 1);
        await expect(entries.last()).toHaveAttribute("data-status", status, { timeout: 30_000 });
        return entries.last();
      };
      await run("set obs 1000", "ok");
      await run("generate x = _n", "ok");
      await run("regress x", "ok");
      // Columns of 4 GB and more: the engine gets no memory for them and traps, without using any.
      const crashed = await run('display "before" \n set obs 1000000000', "error");

      const banner = page.getByTestId(TESTIDS.errorBanner);
      await expect(banner).toHaveAttribute("role", "alert");
      await expect(banner).toContainText("it ran out of memory (it can use 4 GB at most)");
      await expect(banner).toContainText("are back as they were before the command.");
      await expect(crashed).toContainText("The browser engine stopped while running this command.");
      await expect(page.locator("body")).not.toContainText("unreachable");
      // Above the results, not over them.
      const box = (await banner.boundingBox())!;
      const command = (await page.getByTestId(TESTIDS.commandInput).boundingBox())!;
      expect(box.x).toBeGreaterThanOrEqual(0);
      expect(box.x + box.width).toBeLessThanOrEqual(width);
      expect(box.y + box.height).toBeLessThan(command.y);
      await expect(crashed).toBeInViewport();

      const next = await run('display "BACK=" _N "_" e(N) "_" c(k)', "ok");
      await expect(next).toContainText("BACK=1000_1000_1");
      await expect(banner).toHaveCount(0);

      if (width < 1440) return;
      // No crash: a cancelled command, and a file with the name of one.
      await page.getByTestId(TESTIDS.commandInput).fill("sleep 30000");
      await page.getByTestId(TESTIDS.commandInput).press("Enter");
      await page.getByTestId(TESTIDS.cancelButton).click();
      await expect(entries.last()).toHaveAttribute("data-status", "cancelled", { timeout: 15_000 });
      await run("program define hello \n display 1 \n end", "ok");
      await page.getByTestId(TESTIDS.wasmFileInput).setInputFiles({
        name: "unreachable.xlsx",
        mimeType: "application/octet-stream",
        buffer: Buffer.from("no workbook"),
      });
      await expect(entries.last()).toHaveAttribute("data-status", "error", { timeout: 15_000 });
      await expect(banner).toContainText("could not be read");
      // Programs do not survive a restart: there was none.
      await run("hello", "ok");
    });
  }
});
