/**
 * Typed client over a {@link ProtocolTransport}: one method per protocol 1.0 method, with the
 * exact wire method and parameter names. Parameters that were not given are not sent.
 */

import { MAX_PAGE_LIMIT } from "./constants";
import type { ProtocolTransport, RequestOptions } from "./transport";
import type {
  CancelResult,
  DatasetMetaParams,
  DatasetMetaReply,
  DatasetPage,
  DatasetPageParams,
  DatasetSummary,
  DoFile,
  EstimationCard,
  EstimationExport,
  EventBatch,
  EventsPollParams,
  ExecResult,
  ExportFormat,
  FileList,
  FirstPanelGapResult,
  InspectResult,
  MergeCountsResult,
  OpenDtaResult,
  PlotSpec,
  SessionInfo,
  WriteResult,
} from "./types";

/** Drop `undefined` members; return `undefined` when nothing is left. */
function compact(params: Record<string, unknown>): Record<string, unknown> | undefined {
  const out: Record<string, unknown> = {};
  let any = false;
  for (const [key, value] of Object.entries(params)) {
    if (value !== undefined) {
      out[key] = value;
      any = true;
    }
  }
  return any ? out : undefined;
}

export class RustataClient {
  constructor(readonly transport: ProtocolTransport) {}

  // --- session -------------------------------------------------------------------------------

  info(): Promise<SessionInfo> {
    return this.transport.request("session.info");
  }

  /** Execute Stata code. A Stata error is a result (`rc`, `error`), not a rejection. */
  eval(code: string, options?: RequestOptions): Promise<ExecResult> {
    return this.transport.request("session.eval", { code }, options);
  }

  /** `eval` for lines from the editor: several commands restore at their end what they preserve. */
  evalSelection(code: string, options?: RequestOptions): Promise<ExecResult> {
    return this.transport.request("session.eval", { code, selection: true }, options);
  }

  /** Execute a workspace do-file (a missing extension means `.do`). */
  runFile(path: string, options?: RequestOptions): Promise<ExecResult> {
    return this.transport.request("session.run_file", { path }, options);
  }

  /** Interrupt the running request, out of band. A no-op when the session is idle. */
  cancel(): Promise<CancelResult> {
    return this.transport.cancel();
  }

  inspect(): Promise<InspectResult> {
    return this.transport.request("session.inspect");
  }

  // --- dataset -------------------------------------------------------------------------------

  datasetMeta(params: DatasetMetaParams = {}): Promise<DatasetMetaReply> {
    return this.transport.request(
      "dataset.meta",
      compact({ summaries: params.summaries, variables_token: params.variables_token }),
    );
  }

  /** One window of rows. `limit` is at most {@link MAX_PAGE_LIMIT} (500). */
  datasetPage(params: DatasetPageParams = {}): Promise<DatasetPage> {
    if (params.limit !== undefined && (params.limit < 1 || params.limit > MAX_PAGE_LIMIT)) {
      return Promise.reject(
        new RangeError(`dataset.page limit must be between 1 and ${MAX_PAGE_LIMIT}`),
      );
    }
    return this.transport.request(
      "dataset.page",
      compact({
        offset: params.offset,
        limit: params.limit,
        vars: params.vars,
        value_labels: params.value_labels,
        esample: params.esample,
      }),
    );
  }

  datasetSummary(params: { vars?: string[] } = {}): Promise<DatasetSummary> {
    return this.transport.request("dataset.summary", compact({ vars: params.vars }));
  }

  datasetMergeCounts(varName: string): Promise<MergeCountsResult> {
    return this.transport.request("dataset.merge_counts", { var: varName });
  }

  datasetFirstPanelGap(): Promise<FirstPanelGapResult> {
    return this.transport.request("dataset.first_panel_gap");
  }

  // --- estimation ----------------------------------------------------------------------------

  estimationCard(params: { level?: number } = {}): Promise<EstimationCard> {
    return this.transport.request("estimation.card", compact({ level: params.level }));
  }

  estimationExport(
    format: ExportFormat,
    params: { level?: number } = {},
  ): Promise<EstimationExport> {
    return this.transport.request("estimation.export", compact({ format, level: params.level }));
  }

  // --- events and plots ----------------------------------------------------------------------

  eventsPoll(params: EventsPollParams = {}): Promise<EventBatch> {
    return this.transport.request(
      "events.poll",
      compact({ after: params.after, max: params.max, timeout_ms: params.timeout_ms }),
    );
  }

  plotsList(): Promise<{ plots: PlotSpec[] }> {
    return this.transport.request("plots.list");
  }

  /** The plot with `id`, or the latest plot when `id` is omitted. */
  plotsGet(id?: string): Promise<{ plot: PlotSpec }> {
    return this.transport.request("plots.get", compact({ id }));
  }

  // --- files ---------------------------------------------------------------------------------

  filesList(dir?: string): Promise<FileList> {
    return this.transport.request("files.list", compact({ dir }));
  }

  filesReadDo(path: string): Promise<DoFile> {
    return this.transport.request("files.read_do", { path });
  }

  filesWriteDo(path: string, content: string): Promise<WriteResult> {
    return this.transport.request("files.write_do", { path, content });
  }

  /** `use` a workspace `.dta` file, replacing the dataset in memory. */
  filesOpenDta(path: string): Promise<OpenDtaResult> {
    return this.transport.request("files.open_dta", { path });
  }

  /** Import a workspace `.csv`/`.tsv`/`.xlsx`/`.xls` file by literal path, replacing memory. */
  filesImportData(path: string): Promise<OpenDtaResult> {
    return this.transport.request("files.import_data", { path });
  }

  filesSaveDta(path: string, replace?: boolean): Promise<WriteResult> {
    return this.transport.request("files.save_dta", compact({ path, replace }));
  }
}
