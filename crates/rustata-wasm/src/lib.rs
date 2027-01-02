//! Browser WebAssembly (`wasm32-unknown-unknown` + `simd128`) host for Rustata.
//!
//! Wraps [`DirectProtocolSession`] over an in-memory [`MemoryFs`] rooted at `/workspace`,
//! speaking the exact same JSON-RPC 2.0 (`1.0`) protocol as `rustata serve` and the Tauri
//! desktop workbench. Designed to run inside a dedicated browser Web Worker so the main UI
//! thread stays responsive and cancellation can terminate/restart the worker cleanly while
//! restoring workspace files.

#[cfg(target_arch = "wasm32")]
#[global_allocator]
static GLOBAL_ALLOC: rustata_kernel::EvictingSystemAlloc = rustata_kernel::EvictingSystemAlloc;

use std::cell::RefCell;
use std::collections::BTreeSet;
#[cfg(target_arch = "wasm32")]
use std::sync::Arc;

use rustata_kernel::MemoryFs;
use rustata_protocol::{DirectProtocolSession, EventCallback};
use serde_json::json;

/// Synthetic open econometrics tutorials pre-loaded into the browser playground.
pub const TUTORIALS: &[(&str, &str)] = &[
    (
        "01_ols_margins.do",
        r#"* Tutorial 1: OLS, Robust SEs, Margins & Graphics (100% synthetic data)
clear all
set seed 202601
set obs 240

gen double weight = 1.8 + 2.4 * runiform()
gen byte   foreign = runiform() < 0.35
gen double engine = 1.2 + 0.55 * weight + rnormal(0, 0.35)
gen double mpg = 41.0 - 5.2 * weight + 2.8 * foreign - 1.1 * engine + rnormal(0, 2.2)

label variable mpg     "Fuel economy (MPG)"
label variable weight  "Vehicle weight (tons)"
label variable foreign "Imported vehicle"
label variable engine  "Engine displacement (L)"

summarize mpg weight engine foreign

eststo clear
eststo m_ols:    regress mpg weight engine i.foreign
eststo m_robust: regress mpg weight engine i.foreign, vce(robust)
esttab m_ols m_robust, se stats(r2 r2_a N)

margins foreign, at(weight=(2 3 4))

twoway (scatter mpg weight if foreign==0, mcolor(navy)) ///
       (scatter mpg weight if foreign==1, mcolor(cranberry)) ///
       (lfit mpg weight, lcolor(gs4)), ///
       title("Fuel Economy vs. Weight") ///
       xtitle("Weight (tons)") ytitle("MPG") ///
       legend(order(1 "Domestic" 2 "Foreign" 3 "Linear fit"))

graph export "mpg_vs_weight.svg", replace
export delimited mpg weight engine foreign using "synthetic_auto.csv", replace
"#,
    ),
    (
        "02_panel_twfe_reghdfe.do",
        r#"* Tutorial 2: High-Dimensional Fixed Effects & DiD (reghdfe, N = 1,200)
clear all
set seed 202602
set obs 1200

gen int    state = ceil(_n / 24)
gen int    year  = 2000 + mod(_n - 1, 24)
gen byte   treated_state = state <= 25
gen int    treat_year = cond(treated_state, 2012, .)
gen byte   post = (year >= 2012)
gen byte   did = treated_state * post

* State and year fixed effects + idiosyncratic shocks
gen double u_state = 0.0
forvalues s = 1/50 {
    local fe = rnormal(0, 1.5)
    quietly replace u_state = `fe' if state == `s'
}
gen double u_year = 0.08 * (year - 2000) + 0.35 * sin((year - 2000) / 3)
gen double x_ctrl = rnormal(0, 1) + 0.3 * u_state
gen double y = 10 + u_state + u_year + 1.75 * did + 0.65 * x_ctrl + rnormal(0, 0.9)

label variable y      "Outcome index"
label variable did    "Treatment x Post"
label variable x_ctrl "Time-varying covariate"

eststo clear
eststo twfe_base: reghdfe y did, absorb(state year) vce(cluster state)
eststo twfe_ctrl: reghdfe y did x_ctrl, absorb(state year) vce(cluster state)

esttab twfe_base twfe_ctrl, se stats(r2 r2_a N) keep(did x_ctrl)
esttab twfe_base twfe_ctrl using "twfe_results.csv", se stats(r2 N) replace

coefplot twfe_base twfe_ctrl, keep(did x_ctrl) xline(0) ///
    title("TWFE Treatment Effect Estimates (95% CI)")
"#,
    ),
    (
        "03_iv_ivreghdfe.do",
        r#"* Tutorial 3: High-Dimensional FE Instrumental Variables (ivreghdfe, N = 2,000)
clear all
set seed 202603
set obs 2000

gen int    firm = ceil(_n / 20)
gen int    year = 2005 + mod(_n - 1, 20)
gen double fe_firm = sin(firm * 0.7) * 1.4
gen double fe_year = 0.05 * (year - 2005)

* Confounder induces upward OLS bias; z_inst shifts endogenous x_endog cleanly
gen double confounder = rnormal(0, 1)
gen double z_inst = rnormal(0, 1)
gen double x_ctrl = rnormal(0, 1)
gen double x_endog = 0.85 * z_inst + 0.65 * confounder + 0.3 * fe_firm + rnormal(0, 0.6)
gen double y = 4.0 + fe_firm + fe_year + 2.0 * x_endog - 0.5 * x_ctrl + 0.9 * confounder + rnormal(0, 0.7)

label variable y       "Log productivity"
label variable x_endog "Endogenous adoption"
label variable z_inst  "Exogenous cost shifter (IV)"
label variable x_ctrl  "Control covariate"

eststo clear
eststo ols_biased: reghdfe y x_endog x_ctrl, absorb(firm year) vce(cluster firm)
eststo iv_2sls:    ivreghdfe y x_ctrl (x_endog = z_inst), absorb(firm year) cluster(firm)

esttab ols_biased iv_2sls, se keep(x_endog x_ctrl)

display "First-stage F (Kleibergen-Paap rk Wald F) = " %8.2f e(widstat)
save "iv_panel.dta", replace
"#,
    ),
];

/// Core browser workbench state shared between native tests and the `wasm-bindgen` wrapper.
pub struct WorkbenchCore {
    /// What can change the session goes through [`Self::changing`].
    protocol: DirectProtocolSession,
    /// The parts of the last checkpoint, until something can change the session. A host asks for
    /// both after each command, and naming large results reads all of them.
    parts: RefCell<Option<BTreeSet<String>>>,
}

impl WorkbenchCore {
    #[must_use]
    pub fn new(on_event: Option<EventCallback>) -> Self {
        let fs = MemoryFs::new();
        let protocol = DirectProtocolSession::new("wasm-1", fs, on_event);
        Self {
            protocol,
            parts: RefCell::default(),
        }
    }

    fn changing(&mut self) -> &mut DirectProtocolSession {
        self.parts.take();
        &mut self.protocol
    }

    pub fn handle_request(&mut self, request_json: &str) -> String {
        self.changing().handle_json(request_json)
    }

    pub fn upload_file(&self, rel_path: &str, bytes: &[u8]) -> Result<String, String> {
        self.protocol
            .memory_fs()
            .put_workspace_file(rel_path, bytes)
            .map_err(|err| err.to_string())
    }

    pub fn download_file(&self, rel_path: &str) -> Result<Vec<u8>, String> {
        self.protocol
            .memory_fs()
            .get_workspace_file(rel_path)
            .map_err(|err| err.to_string())
    }

    pub fn delete_file(&self, rel_path: &str) -> Result<(), String> {
        self.protocol
            .memory_fs()
            .delete_workspace_file(rel_path)
            .map_err(|err| err.to_string())
    }

    #[must_use]
    pub fn list_workspace_files_json(&self) -> String {
        let files: Vec<serde_json::Value> = self
            .protocol
            .memory_fs()
            .list_workspace_file_metadata()
            .into_iter()
            .map(|meta| json!({ "path": meta.path, "size": meta.size }))
            .collect();
        serde_json::to_string(&files).unwrap_or_else(|_| "[]".to_string())
    }

    #[must_use]
    pub fn peek_workspace_delta_meta_json(&self) -> String {
        let delta = self.protocol.memory_fs().peek_workspace_delta_meta();
        let upserted: Vec<serde_json::Value> = delta
            .upserted
            .into_iter()
            .map(|m| json!({ "path": m.path, "size": m.size, "revision": m.revision }))
            .collect();
        serde_json::to_string(&json!({
            "revision": delta.revision,
            "upserted": upserted,
            "deleted": delta.deleted,
        }))
        .unwrap_or_else(|_| r#"{"revision":0,"upserted":[],"deleted":[]}"#.to_string())
    }

    #[must_use]
    pub fn take_workspace_delta_meta_json(&self) -> String {
        let delta = self.protocol.memory_fs().take_workspace_delta_meta();
        let upserted: Vec<serde_json::Value> = delta
            .upserted
            .into_iter()
            .map(|m| json!({ "path": m.path, "size": m.size, "revision": m.revision }))
            .collect();
        serde_json::to_string(&json!({
            "revision": delta.revision,
            "upserted": upserted,
            "deleted": delta.deleted,
        }))
        .unwrap_or_else(|_| r#"{"revision":0,"upserted":[],"deleted":[]}"#.to_string())
    }

    pub fn ack_workspace_delta(&self, up_to_revision: u64) {
        self.protocol
            .memory_fs()
            .ack_workspace_delta(up_to_revision);
    }

    pub fn mark_workspace_clean(&self) {
        self.protocol.memory_fs().mark_workspace_clean();
    }

    pub fn mark_workspace_path_clean(&self, rel_path: &str) -> Result<String, String> {
        self.protocol
            .memory_fs()
            .mark_workspace_path_clean(rel_path)
            .map_err(|err| err.to_string())
    }

    pub fn seed_tutorials(&self) -> Result<String, String> {
        let mut seeded = Vec::with_capacity(TUTORIALS.len());
        for (name, body) in TUTORIALS {
            let rel = self.upload_file(name, body.as_bytes())?;
            seeded.push(rel);
        }
        serde_json::to_string(&seeded).map_err(|err| err.to_string())
    }

    pub fn export_checkpoint(&self) -> Result<String, String> {
        let (state, parts) = self.protocol.export_checkpoint_json()?;
        self.parts.replace(Some(parts));
        Ok(state)
    }

    pub fn checkpoint_parts(&self) -> Result<Vec<String>, String> {
        if self.parts.borrow().is_none() {
            self.export_checkpoint()?;
        }
        Ok(self.parts.borrow().iter().flatten().cloned().collect())
    }

    pub fn export_checkpoint_part(&self, part: &str) -> Result<Vec<u8>, String> {
        self.protocol.export_checkpoint_part(part)
    }

    pub fn restore_checkpoint(
        &mut self,
        checkpoint_json: &str,
        load_part: impl FnMut(&str) -> Result<Vec<u8>, String>,
        cancelled_request_id_json: Option<&str>,
    ) -> Result<String, String> {
        let cancelled_id = match cancelled_request_id_json {
            Some(raw) if !raw.is_empty() => {
                Some(serde_json::from_str::<serde_json::Value>(raw).map_err(|e| e.to_string())?)
            }
            _ => None,
        };
        let summary =
            self.changing()
                .restore_checkpoint_json(checkpoint_json, load_part, cancelled_id)?;
        serde_json::to_string(&summary).map_err(|err| err.to_string())
    }

    pub fn import_data_file(&mut self, rel_path: &str) -> Result<String, String> {
        let summary = self.changing().import_workspace_data_file(rel_path)?;
        serde_json::to_string(&summary).map_err(|err| err.to_string())
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm_api {
    use super::*;
    use wasm_bindgen::prelude::*;

    /// Browser WebAssembly handle hosted inside a dedicated Web Worker.
    #[wasm_bindgen]
    pub struct WasmWorkbench {
        core: WorkbenchCore,
    }

    #[wasm_bindgen]
    impl WasmWorkbench {
        /// Create a new virtual-filesystem Rustata session.
        ///
        /// When `on_event` is supplied, every emitted JSON-RPC `event` notification is passed
        /// to `on_event(notification_json)` synchronously as execution streams output and state
        /// changes.
        #[wasm_bindgen(constructor)]
        pub fn new(on_event: Option<js_sys::Function>) -> Self {
            let callback: Option<EventCallback> = on_event.map(|func| {
                // WASM runs single-threaded inside its Web Worker; `js_sys::Function` never
                // crosses threads.
                struct SendJsFn(js_sys::Function);
                unsafe impl Send for SendJsFn {}
                unsafe impl Sync for SendJsFn {}
                let wrapped = Arc::new(SendJsFn(func));
                let cb: EventCallback = Arc::new(move |event| {
                    let payload = event.to_notification().to_string();
                    let _ = wrapped
                        .0
                        .call1(&JsValue::NULL, &JsValue::from_str(&payload));
                });
                cb
            });
            Self {
                core: WorkbenchCore::new(callback),
            }
        }

        /// Execute one JSON-RPC 2.0 request and return the JSON-RPC 2.0 response text.
        pub fn handle_request(&mut self, request_json: &str) -> String {
            self.core.handle_request(request_json)
        }

        /// Upload or overwrite a file under `/workspace` (creating parent directories).
        pub fn upload_file(&self, rel_path: &str, bytes: &[u8]) -> Result<String, JsValue> {
            self.core
                .upload_file(rel_path, bytes)
                .map_err(|err| JsValue::from_str(&err))
        }

        /// Download the raw bytes of a file under `/workspace`.
        pub fn download_file(&self, rel_path: &str) -> Result<Vec<u8>, JsValue> {
            self.core
                .download_file(rel_path)
                .map_err(|err| JsValue::from_str(&err))
        }

        /// Delete a file under `/workspace`.
        pub fn delete_file(&self, rel_path: &str) -> Result<(), JsValue> {
            self.core
                .delete_file(rel_path)
                .map_err(|err| JsValue::from_str(&err))
        }

        /// JSON array of `{ path, size }` entries currently stored under `/workspace`
        /// (metadata-only; never clones file contents).
        pub fn list_workspace_files(&self) -> String {
            self.core.list_workspace_files_json()
        }

        /// Inspect pending `/workspace` file mutations as JSON `{ revision, upserted, deleted }`
        /// without cloning file bytes or clearing the dirty set.
        pub fn peek_workspace_delta_meta(&self) -> String {
            self.core.peek_workspace_delta_meta_json()
        }

        /// Drain pending `/workspace` file mutations as JSON `{ revision, upserted, deleted }`
        /// without cloning file bytes.
        pub fn take_workspace_delta_meta(&self) -> String {
            self.core.take_workspace_delta_meta_json()
        }

        /// Acknowledge pending `/workspace` file deltas at or before `up_to_revision`.
        /// Accepts a JS `number` (`f64`, safe integers up to `2^53 - 1`) to avoid `BigInt` coercion.
        pub fn ack_workspace_delta(&self, up_to_revision: f64) {
            if up_to_revision.is_finite() && up_to_revision >= 0.0 {
                self.core.ack_workspace_delta(up_to_revision as u64);
            }
        }

        /// Clear all pending `/workspace` dirty/deleted tracking entries (e.g. after restoring an
        /// already-cached file set into a freshly spawned worker).
        pub fn mark_workspace_clean(&self) {
            self.core.mark_workspace_clean();
        }

        /// Clear dirty/deleted tracking for a single workspace-relative path and return its
        /// normalized relative path.
        pub fn mark_workspace_path_clean(&self, rel_path: &str) -> Result<String, JsValue> {
            self.core
                .mark_workspace_path_clean(rel_path)
                .map_err(|err| JsValue::from_str(&err))
        }

        /// Seed the 3 synthetic open econometrics tutorials into `/workspace`.
        pub fn seed_tutorials(&self) -> Result<String, JsValue> {
            self.core
                .seed_tutorials()
                .map_err(|err| JsValue::from_str(&err))
        }

        /// Export committed session state + event sequence cursor as JSON for Cancel recovery.
        /// The datasets and large results are not in it: see `checkpoint_parts`.
        pub fn export_checkpoint(&self) -> Result<String, JsValue> {
            self.core
                .export_checkpoint()
                .map_err(|err| JsValue::from_str(&err))
        }

        /// Names of the datasets and large results a checkpoint exported now refers to. A name
        /// always stands for the same contents, in this engine and in any other, so the page keeps
        /// them by name.
        pub fn checkpoint_parts(&self) -> Result<Vec<String>, JsValue> {
            self.core
                .checkpoint_parts()
                .map_err(|err| JsValue::from_str(&err))
        }

        /// The bytes of one of `checkpoint_parts`.
        pub fn export_checkpoint_part(&self, part: &str) -> Result<Vec<u8>, JsValue> {
            self.core
                .export_checkpoint_part(part)
                .map_err(|err| JsValue::from_str(&err))
        }

        /// Restore a previously exported checkpoint (and optionally record a `cancelled` event).
        /// `load_part(name)` returns the `Uint8Array` of a part, and is called once for each.
        pub fn restore_checkpoint(
            &mut self,
            checkpoint_json: &str,
            load_part: &js_sys::Function,
            cancelled_request_id_json: Option<String>,
        ) -> Result<String, JsValue> {
            let load = |part: &str| {
                load_part
                    .call1(&JsValue::NULL, &JsValue::from_str(part))
                    .ok()
                    .and_then(|bytes| bytes.dyn_into::<js_sys::Uint8Array>().ok())
                    .map(|bytes| bytes.to_vec())
                    .ok_or_else(|| format!("part {part} of the saved session is missing"))
            };
            self.core
                .restore_checkpoint(checkpoint_json, load, cancelled_request_id_json.as_deref())
                .map_err(|err| JsValue::from_str(&err))
        }

        /// Import a workspace-rooted CSV/TSV/Excel file without `cd` or Stata string interpolation.
        pub fn import_data_file(&mut self, rel_path: &str) -> Result<String, JsValue> {
            self.core
                .import_data_file(rel_path)
                .map_err(|err| JsValue::from_str(&err))
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub use wasm_api::WasmWorkbench;

#[cfg(test)]
mod tests {
    use super::*;

    fn rpc(
        wb: &mut WorkbenchCore,
        id: u64,
        method: &str,
        params: serde_json::Value,
    ) -> serde_json::Value {
        let req = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        let raw = wb.handle_request(&req.to_string());
        serde_json::from_str(&raw).expect("valid JSON-RPC response")
    }

    #[test]
    fn tutorials_run_cleanly_in_memory_fs_workbench() {
        let mut wb = WorkbenchCore::new(None);
        wb.seed_tutorials().expect("seed tutorials");
        let listed = rpc(&mut wb, 1, "files.list", json!({}));
        let entries = listed["result"]["entries"]
            .as_array()
            .expect("entries array");
        assert_eq!(entries.len(), 3);

        // Tutorial 1: OLS + margins + twoway + SVG export + CSV export
        let r1 = rpc(
            &mut wb,
            2,
            "session.run_file",
            json!({ "path": "01_ols_margins.do" }),
        );
        assert_eq!(r1["result"]["ok"], true, "tutorial 1 failed: {r1}");
        let svg_bytes = wb.download_file("mpg_vs_weight.svg").expect("svg");
        assert!(String::from_utf8_lossy(&svg_bytes).contains("<svg"));
        assert!(!wb
            .download_file("synthetic_auto.csv")
            .expect("csv")
            .is_empty());

        // Tutorial 2: Panel TWFE reghdfe + esttab CSV + coefplot
        let r2 = rpc(
            &mut wb,
            3,
            "session.run_file",
            json!({ "path": "02_panel_twfe_reghdfe.do" }),
        );
        assert_eq!(r2["result"]["ok"], true, "tutorial 2 failed: {r2}");
        let csv_bytes = wb.download_file("twfe_results.csv").expect("twfe csv");
        assert!(String::from_utf8_lossy(&csv_bytes).contains("did"));

        // Tutorial 3: High-dimensional FE IV ivreghdfe + save .dta
        let r3 = rpc(
            &mut wb,
            4,
            "session.run_file",
            json!({ "path": "03_iv_ivreghdfe.do" }),
        );
        assert_eq!(r3["result"]["ok"], true, "tutorial 3 failed: {r3}");
        assert!(!wb.download_file("iv_panel.dta").expect("iv dta").is_empty());

        // Confirm files.open_dta roundtrips saved .dta cleanly
        let open = rpc(
            &mut wb,
            5,
            "files.open_dta",
            json!({ "path": "iv_panel.dta" }),
        );
        assert_eq!(open["result"]["n_obs"], 2000);
    }

    #[test]
    fn memory_fs_enforces_replace_saveold_vfs_and_protocol_parity() {
        let mut wb = WorkbenchCore::new(None);

        // 1. session.inspect reports relative working_directory "." and confinement uses standard prefix
        let insp = rpc(&mut wb, 1, "session.inspect", json!({}));
        assert_eq!(insp["result"]["working_directory"], ".");
        let esc = rpc(&mut wb, 2, "session.eval", json!({ "code": "cd \"/outside\"" }));
        assert_eq!(esc["result"]["rc"], 603);
        assert!(
            esc["result"]["error"]["message"]
                .as_str()
                .unwrap_or("")
                .contains("workspace root violation:"),
            "unexpected confinement msg: {esc}"
        );

        // 2. outfile & postfile refuse overwrite without replace (rc 602, bytes unchanged)
        wb.upload_file("existing.raw", b"KEEP-RAW").unwrap();
        wb.upload_file("existing.dta", b"KEEP-DTA").unwrap();
        let setup = rpc(&mut wb, 3, "session.eval", json!({ "code": "set obs 2\ngen x = _n" }));
        assert_eq!(setup["result"]["ok"], true);

        let of_fail = rpc(&mut wb, 4, "session.eval", json!({ "code": "outfile x using existing.raw" }));
        assert_eq!(of_fail["result"]["rc"], 602, "outfile overwrote: {of_fail}");
        assert_eq!(wb.download_file("existing.raw").unwrap(), b"KEEP-RAW");

        let pf_fail = rpc(&mut wb, 5, "session.eval", json!({ "code": "postfile h x using existing.dta" }));
        assert_eq!(pf_fail["result"]["rc"], 602, "postfile overwrote: {pf_fail}");
        assert_eq!(wb.download_file("existing.dta").unwrap(), b"KEEP-DTA");

        // With replace, both succeed
        let of_ok = rpc(&mut wb, 6, "session.eval", json!({ "code": "outfile x using existing.raw, replace" }));
        assert_eq!(of_ok["result"]["ok"], true);
        assert_ne!(wb.download_file("existing.raw").unwrap(), b"KEEP-RAW");

        let pf_ok = rpc(&mut wb, 7, "session.eval", json!({
            "code": "postfile h x using existing.dta, replace\npost h (42)\npostclose h"
        }));
        assert_eq!(pf_ok["result"]["ok"], true);

        // 3. saveold version(12) writes format 115 (and nolabel drops value labels)
        let so = rpc(&mut wb, 8, "session.eval", json!({
            "code": "clear\nset obs 2\ngen x = _n\nlabel define xl 1 \"one\"\nlabel values x xl\nsaveold old12.dta, version(12) nolabel replace\ndtaversion old12.dta\ndisplay \"VER=\" r(version)"
        }));
        assert_eq!(so["result"]["ok"], true, "saveold failed: {so}");
        assert!(so["result"]["output"].as_str().unwrap_or("").contains("VER=115"), "wrong version: {so}");

        // 4. Stata fileexists(), Mata fileexists()/fopen/fput/fget/cat/unlink, and sysuse use MemoryFs
        let vfs = rpc(&mut wb, 9, "session.eval", json!({
            "code": "display \"SFE=\" fileexists(\"old12.dta\")\nmata:\nst_numscalar(\"mfe\", fileexists(\"old12.dta\"))\nfh = fopen(\"mtest.txt\", \"w\")\nfput(fh, \"hello-wasm\")\nfclose(fh)\nst_strscalar(\"mcat\", cat(\"mtest.txt\")[1,1])\nunlink(\"mtest.txt\")\nst_numscalar(\"mfe_after\", fileexists(\"mtest.txt\"))\nend\ndisplay \"MFE=\" scalar(mfe) \" MCAT=\" scalar(mcat) \" AFTER=\" scalar(mfe_after)\nsysuse old12, clear\ndisplay \"SYSUSE_N=\" _N"
        }));
        assert_eq!(vfs["result"]["ok"], true, "vfs test failed: {vfs}");
        let out = vfs["result"]["output"].as_str().unwrap_or("");
        assert!(out.contains("SFE=1"), "Stata fileexists failed: {out}");
        assert!(out.contains("MFE=1"), "Mata fileexists failed: {out}");
        assert!(out.contains("MCAT=hello-wasm"), "Mata fopen/cat failed: {out}");
        assert!(out.contains("AFTER=0"), "Mata unlink failed: {out}");
        assert!(out.contains("SYSUSE_N=2"), "sysuse failed: {out}");

        // 5. Excel export + workspace-rooted import after `cd sub`
        wb.upload_file("data.csv", b"v\n100\n200\n").unwrap();
        wb.upload_file("sub/data.csv", b"v\n999\n").unwrap();
        let ex = rpc(&mut wb, 10, "session.eval", json!({
            "code": "export excel using book.xlsx, firstrow(variables) replace\ncd sub"
        }));
        assert_eq!(ex["result"]["ok"], true, "export excel failed: {ex}");
        // Workspace-rooted import of root data.csv must NOT pick sub/data.csv!
        let imp_csv: serde_json::Value =
            serde_json::from_str(&wb.import_data_file("data.csv").unwrap()).unwrap();
        assert_eq!(imp_csv["n_obs"], 2);
        let check_v = rpc(&mut wb, 11, "session.eval", json!({ "code": "summarize v, meanonly\ndisplay \"SUM=\" r(sum)" }));
        assert!(check_v["result"]["output"].as_str().unwrap_or("").contains("SUM=300"), "imported wrong csv: {check_v}");

        let imp_xls: serde_json::Value =
            serde_json::from_str(&wb.import_data_file("book.xlsx").unwrap()).unwrap();
        assert_eq!(imp_xls["n_obs"], 2);

        // 6. events.poll with nonzero timeout_ms returns immediately without trapping
        let poll = rpc(&mut wb, 12, "events.poll", json!({ "after": 9999, "timeout_ms": 250 }));
        assert!(poll["error"].is_null(), "events.poll errored: {poll}");
        assert_eq!(poll["result"]["events"].as_array().unwrap().len(), 0);

        // 7. Checkpoint export & restore preserves dataset, e(), e(sample), preserve/restore,
        //    unsaved-changes dirty flag (rc 4), tempname/tempvar counters, and cancelled event
        let mut wb1 = WorkbenchCore::new(None);
        let s1 = rpc(&mut wb1, 1, "session.eval", json!({
            "code": "set obs 4\ngen x = _n\ngen y = 3*x + mod(_n, 3)\nquietly regress y x\npreserve\nreplace x = 99\ntempname old_tn\ntempvar old_tv"
        }));
        assert_eq!(s1["result"]["ok"], true);
        let cp = wb1.export_checkpoint().unwrap();

        let mut wb2 = WorkbenchCore::new(None);
        let restored: serde_json::Value = serde_json::from_str(
            &wb2.restore_checkpoint(&cp, |part| wb1.export_checkpoint_part(part), Some("2"))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(restored["n_obs"], 4);
        assert_eq!(restored["n_vars"], 2);
        let e_check = rpc(&mut wb2, 3, "session.eval", json!({ "code": "display e(cmd) \" \" e(N)" }));
        assert_eq!(e_check["result"]["output"], "regress 4\n");

        // Verify tempname/tempvar counters survived (new allocation must NOT alias __000000!)
        let tn_check = rpc(&mut wb2, 30, "session.eval", json!({
            "code": "tempname fresh_tn\nscalar `old_tn' = 3\nscalar `fresh_tn' = 9\ndisplay \"TN=\" scalar(`old_tn') \",\" scalar(`fresh_tn') \",\" (\"`old_tn'\" != \"`fresh_tn'\")"
        }));
        assert_eq!(tn_check["result"]["ok"], true, "tempname check failed: {tn_check}");
        assert!(
            tn_check["result"]["output"].as_str().unwrap_or("").contains("TN=3,9,1"),
            "tempname aliased after checkpoint restore: {tn_check}"
        );

        // Verify e(sample) count survived (4 observations, NOT 0!)
        let esamp = rpc(&mut wb2, 4, "session.eval", json!({ "code": "count if e(sample)\ndisplay \"ESAMP=\" r(N)" }));
        assert!(esamp["result"]["output"].as_str().unwrap_or("").contains("ESAMP=4"), "e(sample) lost: {esamp}");

        // Verify dirty flag rc 4 protection survived
        wb2.upload_file("dummy.dta", &wb.download_file("old12.dta").unwrap()).unwrap();
        let dirty_guard = rpc(&mut wb2, 5, "session.eval", json!({ "code": "use dummy.dta" }));
        assert_eq!(dirty_guard["result"]["rc"], 4, "dirty rc 4 lost: {dirty_guard}");

        // Verify preserve/restore survived (rc 0, NOT rc 622, and x returns to 1..4 -> sum 10!)
        let rest = rpc(&mut wb2, 6, "session.eval", json!({ "code": "restore\nsummarize x, meanonly\ndisplay r(sum)" }));
        assert_eq!(rest["result"]["ok"], true, "restore failed: {rest}");
        assert_eq!(rest["result"]["output"], "10\n");

        let poll_after = rpc(&mut wb2, 7, "events.poll", json!({ "after": 0 }));
        let events = poll_after["result"]["events"].as_array().unwrap();
        assert!(events.iter().any(|e| e["kind"] == "cancelled" && e["request_id"] == 2));

        // 8. Virtual Mata append preserves pre-existing contents across repeated writes,
        //    concurrent/interleaved handles, untouched handle closes, AND fseek(..., 0, 1) -> ftell!
        wb2.upload_file("seed.txt", b"seed\n").unwrap();
        wb2.upload_file("app.txt", b"seed\n").unwrap();
        let mata_app = rpc(&mut wb2, 8, "session.eval", json!({
            "code": "mata:\nh = fopen(\"seed.txt\", \"a\")\nfseek(h, 0, 1)\nst_numscalar(\"seed_end\", ftell(h))\nfput(h, \"first\")\nfput(h, \"second\")\nfclose(h)\nh1 = fopen(\"app.txt\", \"a\")\nh2 = fopen(\"app.txt\", \"a\")\nfput(h2, \"from_h2\")\nfclose(h2)\nfclose(h1)\nh3 = fopen(\"app.txt\", \"a\")\nh4 = fopen(\"app.txt\", \"a\")\nfput(h3, \"from_h3\")\nfput(h4, \"from_h4\")\nfclose(h4)\nfclose(h3)\nend\ndisplay \"END=\" scalar(seed_end)"
        }));
        assert_eq!(mata_app["result"]["ok"], true, "mata append test failed: {mata_app}");
        assert!(
            mata_app["result"]["output"].as_str().unwrap_or("").contains("END=5"),
            "fseek(End) ftell wrong on append handle: {mata_app}"
        );
        assert_eq!(
            String::from_utf8(wb2.download_file("seed.txt").unwrap()).unwrap(),
            "seed\nfirst\nsecond\n",
            "repeated Mata append truncated pre-existing content!"
        );
        assert_eq!(
            String::from_utf8(wb2.download_file("app.txt").unwrap()).unwrap(),
            "seed\nfrom_h2\nfrom_h3\nfrom_h4\n",
            "concurrent/interleaved Mata append lost data!"
        );
    }

    #[test]
    fn workspace_metadata_listing_and_delta_snapshots_skip_unchanged_large_files() {
        let mut wb = WorkbenchCore::new(None);

        // Simulate host uploading a large dataset and immediately marking it clean (already cached).
        let big_csv = "x,y\n".to_string() + &"1,2\n".repeat(4096);
        let rel = wb.upload_file("big_panel.csv", big_csv.as_bytes()).unwrap();
        assert_eq!(rel, "big_panel.csv");
        assert_eq!(wb.mark_workspace_path_clean("big_panel.csv").unwrap(), "big_panel.csv");

        // Metadata listing reports exact byte size without cloning bytes.
        let listed: Vec<serde_json::Value> =
            serde_json::from_str(&wb.list_workspace_files_json()).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0]["path"], "big_panel.csv");
        assert_eq!(listed[0]["size"], big_csv.len());

        // Running Stata that reads big_panel.csv and writes small output.csv dirties ONLY output.csv!
        let r = rpc(
            &mut wb,
            1,
            "session.eval",
            json!({
                "code": "import delimited using big_panel.csv, clear\nkeep in 1/5\nexport delimited using small_out.csv, replace"
            }),
        );
        assert_eq!(r["result"]["ok"], true, "eval failed: {r}");

        let delta: serde_json::Value =
            serde_json::from_str(&wb.peek_workspace_delta_meta_json()).unwrap();
        let rev = delta["revision"].as_u64().unwrap();
        assert!(rev >= 2);
        let upserted = delta["upserted"].as_array().unwrap();
        assert_eq!(upserted.len(), 1);
        assert_eq!(upserted[0]["path"], "small_out.csv");
        assert!(delta["deleted"].as_array().unwrap().is_empty());

        // Acknowledging clears pending delta; subsequent peek is empty.
        wb.ack_workspace_delta(rev);
        let empty: serde_json::Value =
            serde_json::from_str(&wb.peek_workspace_delta_meta_json()).unwrap();
        assert!(empty["upserted"].as_array().unwrap().is_empty());
        assert!(empty["deleted"].as_array().unwrap().is_empty());

        // Stata `erase` marks the file deleted in the next delta without touching big_panel.csv.
        let r2 = rpc(
            &mut wb,
            2,
            "session.eval",
            json!({ "code": "erase small_out.csv" }),
        );
        assert_eq!(r2["result"]["ok"], true, "erase failed: {r2}");
        let del_delta: serde_json::Value =
            serde_json::from_str(&wb.take_workspace_delta_meta_json()).unwrap();
        assert!(del_delta["upserted"].as_array().unwrap().is_empty());
        assert_eq!(del_delta["deleted"], json!(["small_out.csv"]));
    }

    /// The names of the parts are kept until something can change the session.
    #[test]
    fn names_of_parts_follow_every_change() {
        let mut live = WorkbenchCore::new(None);
        let mut seen = Vec::new();
        for (id, code) in [
            "set obs 3",
            "gen x = _n",
            "display 1",
            "matrix a = J(40, 40, 1)",
            "matrix a[1, 1] = 2",
            "matrix drop a",
        ]
        .into_iter()
        .enumerate()
        {
            let made = rpc(&mut live, id as u64, "session.eval", json!({ "code": code }));
            assert_eq!(made["result"]["ok"], true, "{made}");
            let before = live.checkpoint_parts().unwrap();
            let state = live.export_checkpoint().unwrap();
            assert_eq!(live.checkpoint_parts().unwrap(), before, "{code}");
            let mut copy = WorkbenchCore::new(None);
            copy.checkpoint_parts().unwrap();
            let mut asked = 0;
            let load = |part: &str| {
                asked += 1;
                assert!(before.iter().any(|name| name == part), "{code}: {part}");
                live.export_checkpoint_part(part)
            };
            copy.restore_checkpoint(&state, load, None).unwrap();
            assert_eq!(asked, before.len(), "{code}");
            assert_eq!(copy.checkpoint_parts().unwrap().len(), before.len(), "{code}");
            seen.push(before);
        }
        live.upload_file("three.csv", b"x\n1\n2\n3\n").unwrap();
        live.import_data_file("three.csv").unwrap();
        seen.push(live.checkpoint_parts().unwrap());
        let same: Vec<bool> = seen.windows(2).map(|two| two[0] == two[1]).collect();
        assert_eq!(same, [false, true, false, false, false, false]);
    }

    /// Several commands from the editor restore what they preserve; what was preserved before is
    /// still there when the engine starts again from its checkpoint.
    #[test]
    fn selections_restore_what_they_preserve() {
        let mut live = WorkbenchCore::new(None);
        for (code, rc, rows) in [
            ("set obs 10\ngenerate x = _n", 0, 10),
            ("preserve\nkeep if x < 4\nsummarize x", 0, 10),
            ("preserve\nkeep if x < 4\nsummarize nosuch\nrestore", 111, 10),
            ("preserve", 0, 10),
            ("drop in 10", 0, 9),
            ("preserve\nkeep if x < 4", 0, 9),
        ] {
            let params = json!({ "code": code, "selection": true });
            let made = rpc(&mut live, 1, "session.eval", params);
            assert_eq!(made["result"]["rc"], rc, "{code}: {made}");
            assert_eq!(made["result"]["n_obs"], rows, "{code}: {made}");
        }
        let state = live.export_checkpoint().unwrap();
        let mut again = WorkbenchCore::new(None);
        again
            .restore_checkpoint(&state, |part| live.export_checkpoint_part(part), None)
            .unwrap();
        let params = json!({ "code": "keep if x < 2\nrestore", "selection": true });
        let made = rpc(&mut again, 2, "session.eval", params);
        assert_eq!((&made["result"]["rc"], &made["result"]["n_obs"]), (&json!(0), &json!(10)));
    }

    /// Without `float_roundtrip`, `serde_json` reads about one number in ten one bit off.
    #[test]
    fn restored_numbers_are_exact() {
        let mut live = WorkbenchCore::new(None);
        let numbers = "set seed 7\nforvalues i = 1/200 {\nscalar s`i' = rnormal()\n}";
        let made = rpc(&mut live, 1, "session.eval", json!({ "code": numbers }));
        assert_eq!(made["result"]["ok"], true, "{made}");
        let state = live.export_checkpoint().unwrap();
        let mut restored = WorkbenchCore::new(None);
        restored
            .restore_checkpoint(&state, |part| live.export_checkpoint_part(part), None)
            .unwrap();
        let show = json!({ "code": "forvalues i = 1/200 {\ndisplay %21x s`i'\n}" });
        let expected = rpc(&mut live, 2, "session.eval", show.clone());
        assert_eq!(expected["result"]["output"].as_str().unwrap().lines().count(), 200);
        let answer = rpc(&mut restored, 2, "session.eval", show);
        assert_eq!(answer["result"]["output"], expected["result"]["output"]);
    }
}
