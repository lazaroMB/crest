# Architecture

crest follows a hexagonal architecture (ports and adapters):

- The domain and the use cases know nothing about GPUI, HTTP, Lua, SQLite or external processes.
- All of that lives in adapters that implement traits (**ports**) defined in `application-core`.
- The binary is the only place that wires all the pieces together.

## Layers and crates

```mermaid
flowchart TB
    subgraph bin["crates/bin · crest (composition root)"]
        root["root.rs · build_app"]
        gui["gui.rs · UiController"]
        headless["headless/ · HeadlessSink, StdinApproval, StdinForm"]
    end
    subgraph ui["crates/ui · GPUI"]
        session["Session, Timeline, Input, Status, Picker, Tree, Approval, UiForm, ModalHost, SysBoard, render3d"]
    end
    subgraph adapters["crates/adapters/*"]
        anthropic["anthropic"]
        search["search (rg, fzf)"]
        fs["fs"]
        shell["shell"]
        store["store (SQLite)"]
        lua["lua (mlua)"]
        mcp["mcp (rmcp)"]
        telemetry["telemetry"]
        export["export (board.html)"]
        compute["compute (stats, numbat)"]
        formats["formats (JUnit, SARIF, WaveDrom, datasets, molecules)"]
    end
    subgraph app["crates/app · application"]
        flows["flows/ · research, implement"]
        tools["tools/ · files, components, compute, formats, task, simulate, mcp, plugin"]
        simulate["usecases/simulate"]
    end
    subgraph core["crates/app-core · application-core"]
        ports["ports/*"]
        usecases["usecases/ · run_turn, compact, resume, compute, open_file"]
        coretools["tools/ · registry, budget, form, web"]
        keymap["keymap.rs, cost.rs, theme/, privacy"]
    end
    domain["crates/domain · pure types and rules"]

    bin --> ui & adapters & app & domain
    ui --> core & domain
    adapters --> core & domain
    lua --> app
    app --> core
    core --> domain
```

| Crate (package) | Path | Contents |
| --- | --- | --- |
| `domain` | `crates/domain` | Pure types and rules: the conversation (`Session`, `Turn`, `Message`), `Block` and its payloads (`BlockKind`, `BlockTag` and `BlockSpec` from the `block_kinds!` list), `ModelPolicy` and roles, `PermissionPolicy`, `WorkspacePath` and sensitive paths, research types (`Evidence`, `Hypothesis`, `Constraint`, `Decision`), the `plan.json` schema and `sysmodel` (the `crest.sysmodel/v1` model, its expression language, lint, the deterministic simulator, traces, the assertion checker, the board layout and its renderer-agnostic 3D scene). No tokio, no I/O. |
| `application-core` | `crates/app-core` | Ports (async traits), retries and model fallback over any provider (`llm_retry`), the router of prefixed model ids (`providers`), use cases (`AgentService::run_turn`, compaction, resume, `/open`, compute), the tool registry and result budgets, the tools the loop knows by name (`ask_user`, `web_search`, `web_fetch`), privacy, themes, the keymap parser, cost. Its unit tests mount the fakes of `application-testing` as `crate::testing`. |
| `application` | `crates/app` | The heavy half: the graph-flow workflows (research, implement), the rest of the tool definitions (files, components, compute, formats, task, MCP, plugin, `simulate_solution`) and the `simulate` use case. Re-exports the modules of `application-core` under the same paths (`application::ports`, `application::usecases::run_turn`…). Only `adapter-lua` and `crest` depend on it, so a change to a tool rebuilds neither `ui` nor the other adapters. Its unit tests mount the same fakes. |
| `application-testing` | `crates/app-testing` | In-memory fakes of every port (`ScriptedLlm`, `InMemoryFs`, `RecordingSink`…), used only as a dev-dependency by the adapters, `ui` and `crest`. Written against `application-core`. |
| `adapter-anthropic` | `crates/adapters/anthropic` | Messages API with SSE streaming, the `GET /v1/models` catalog and server tools (web search and fetch); also the client of OpenCode's Messages endpoint and the keys' entries in the secrets file (through `platform::secrets`). |
| `adapter-openai` | `crates/adapters/openai` | OpenAI Chat Completions and Responses with SSE streaming, and the `GET /models` catalog (OpenCode's GPT, Grok and open models). |
| `adapter-support` | `crates/adapters/support` | What the model adapters share: the server-sent events loop and its `Decoder` trait, the reqwest client, `retry-after`, the typed error of an HTTP status (rejected keys and full contexts included) and `TokioClock`, the real clock of the retries. |
| `adapter-search` | `crates/adapters/search` | `rg --files`, `rg --json` and `fzf --filter` as processes without a shell. Includes version detection. |
| `adapter-fs` | `crates/adapters/fs` | Reading and writing through `WorkspaceGuard` (canonicalization and sensitive paths) and diffs with `similar`. |
| `adapter-shell` | `crates/adapters/shell` | `tokio::process` with a timeout, `cwd` in the workspace and capped output. |
| `adapter-web` | `crates/adapters/web` | `WebPort` over `curl` (no shell, minimal environment, headers on stdin): DuckDuckGo HTML, SearXNG or Brave search, and pages to text with `html2text`. |
| `adapter-store` | `crates/adapters/store` | SQLite (embedded `rusqlite`): sessions and graph-flow's `SessionStorage`. |
| `adapter-lua` | `crates/adapters/lua` | `mlua` host (Lua 5.4) on its own thread, with the sandbox, config loading and merging, and the `app` API. |
| `adapter-mcp` | `crates/adapters/mcp` | `rmcp` client (stdio and streamable HTTP). |
| `adapter-export` | `crates/adapters/export` | `SimExport`: the self-contained `board.html` replay of a simulated board, with three.js r160 vendored in `vendor/three/` (MIT) and inlined. |
| `adapter-compute` | `crates/adapters/compute` | `StatsEngine`: crest-stats (descriptives, t / rank / χ² / Fisher tests, OLS, correlation with assumption checks and misuse warnings, on `statrs`) and crest-calc (`numbat` unit sheets and conversions); every result is a `Computed` envelope with BLAKE3 input hashes and reproduce lines. Synchronous and CPU-bound: callers run it on a blocking thread. |
| `adapter-formats` | `crates/adapters/formats` | `Formats`: JUnit XML (`quick-xml`), SARIF 2.1.0 (own serde structs), WaveDrom to SVG (`wavedrom`), CSV/TSV/JSON-lines/Parquet previews and profiles (`parquet` record API, no arrow), 2D molecules from SMILES (`chematic`), traces from OTLP/Jaeger/Zipkin JSON, profiles from folded stacks and pprof (own `prost` structs, `flate2`) and logs from JSON lines, logfmt and text. |
| `adapter-telemetry` | `crates/adapters/telemetry` | `tracing` spans and, with the `langfuse` feature, OTLP export to Langfuse. |
| `ui` | `crates/ui` | The GPUI window and `gpui-component`: virtualized timeline, blocks (one `BlockView` per kind in `blocks/`, looked up by `BlockTag` in `blocks::VIEWS`), modal input, status bar, tree, pickers, approval dialog, plugin modals, the simulation board (`sysboard/`) and its offscreen wgpu renderer (`render3d/`). |
| `crest` | `crates/bin` | Composition root: CLI, adapter construction, window or headless. |

## Ports and adapters

| Port | File | Methods | Real adapter | Fake (`application-testing`) |
| --- | --- | --- | --- | --- |
| `LlmPort` | `ports/llm.rs` | `stream(LlmRequest)`, `count_tokens` | `adapter_anthropic::AnthropicLlm`. In the research workflow it is wrapped by `WebToolsLlm` (bin). | `llm::ScriptedLlm` |
| `ModelCatalogPort` | `ports/llm.rs` | `list_models()` | `adapter_anthropic::AnthropicCatalog` | `llm::FakeModelCatalog` |
| `McpPort` | `ports/mcp.rs` | `list_tools`, `call_tool`, `servers`, `restart`, `set_enabled`, `login`, `logout` | `adapter_mcp::McpManager` (per-server timeouts, live add/replace/remove, a log per server, `probe`) | `llm::FakeMcp` |
| `FileSystemPort` | `ports/fs.rs` | `root`, `read_file`, `read_bytes`, `read_head`, `exists`, `prepare_edit`, `prepare_write`, `apply` | `adapter_fs::LocalFs` | `fs::InMemoryFs` |
| `FileSearchPort` | `ports/search.rs` | `list_files`, `find_file`, `tree` | `adapter_search::RipgrepSearch` | `fs::InMemoryFs` |
| `ContentSearchPort` | `ports/search.rs` | `grep` | `adapter_search::RipgrepSearch` | `fs::InMemoryFs` |
| `ShellPort` | `ports/shell.rs` | `run`, `classify` | `adapter_shell::LocalShell` | `fs::ScriptedShell` |
| `ApprovalPort` | `ports/approval.rs` | `request(ApprovalRequest)` | `ui::approval::UiApproval` (window), `crest::headless::StdinApproval` (terminal) | `system::ScriptedApproval` |
| `PermissionStorePort` | `ports/permissions.rs` | `load`, `save` (the project's `.crest/permissions.local.toml`; parsing and writing the TOML are pure functions there) | `crest::permissions::FilePermissionStore` | `permissions::MemoryPermissionStore` |
| `EventSink` | `ports/events.rs` | `emit(DomainEvent)` | `crest::gui::ChannelSink`, `crest::headless::HeadlessSink`. Both are wrapped in a `TimelineSink` (bin), which records the timeline that gets saved. | `system::RecordingSink` |
| `SessionStorePort` | `ports/store.rs` | `save`, `load`, `latest_for_workspace`, `list`, `delete` | `adapter_store::SqliteSessionStore` | `system::InMemorySessionStore` |
| `PluginHostPort` | `ports/plugin.rs` | `load_config`, `invoke_callback`, `call_tool`, `run_hook` | `adapter_lua::LuaHandle` | `system::FakePluginHost` |
| `ThemeSourcePort` | `ports/theme.rs` | `list`, `load(name)` (sync; theme files are small and local) | `adapter_lua::LuaThemeSource` (`<config dir>/themes/*.lua`, each in a fresh sandbox) | `theme::FakeThemes` |
| `ComputePort` | `ports/compute.rs` | `describe`, `test`, `regress`, `correlate`, `calc`, `convert`, `recompute`, `run` (sync, CPU-bound) | `adapter_compute::StatsEngine` | `compute::FakeCompute` |
| `FormatsPort` | `ports/formats.rs` | `parse_test_report`, `parse_sarif`, `render_wavedrom`, `preview_dataset`, `depict_molecule`, `parse_trace`, `parse_profile`, `parse_logs` (sync) | `adapter_formats::Formats` | `formats::FakeFormats` |
| `FormPort` | `ports/form.rs` | `ask(FormRequest) → FormResponse` | `ui::form::UiForm` (window), `crest::headless::StdinForm` (terminal) | `form::ScriptedForm` |
| `SimExport` | `ports/sim.rs` | `board_html(&Board)` | `adapter_export::HtmlExporter` | — (the use case tests use a stub) |
| `TelemetryPort` | `ports/telemetry.rs` | `turn_started`, `llm_call`, `tool_call`, `turn_finished` | `adapter_telemetry::TracingTelemetry` (and `NoopTelemetry` in the port itself) | `system::RecordingTelemetry` |
| `SessionStorage` (graph-flow trait) | — | — | `adapter_store::SqliteFlowStorage` | graph-flow's in-memory storage |
| `DiscoveryLogPort` | `ports/discovery.rs` | `start`, `append` (replays and judges before writing), `load`, `list`, `put_artifact`, `artifact`, `artifacts` | `adapter_store::SqliteDiscoveryStore` | `discovery::MemoryDiscoveryLog` |
| `SourceStorePort` | `ports/discovery.rs` | `put`, `get`, `sources` | `adapter_store::SqliteDiscoveryStore` | `discovery::MemorySourceStore` |

Themes are split the same way: `domain::theme` holds the colors, the tokens and how missing ones are derived; `application_core::theme` parses theme tables, resolves `extends` and keeps the catalog (built-in TwoCrest, files, `app.theme.define`); `ui::theme` is the only place that maps a resolved theme onto gpui-component (and keeps it as a global for crest's own views).

The UI also defines its own inbound port, `ui::session::SessionController`, with the methods `run_turn`, `permission_mode`, `models`, `new_session`, `run_callback`, `run_command`, `recompute` (re-runs a computed card's envelope), `permission_rules` / `remove_permission_rule` / `promote_permission_rule` (for `/permissions`, over `usecases::permissions`) and `mcp_servers` / `mcp_act` / `mcp_save` / `mcp_remove` / `mcp_test` / `mcp_changes` (for the MCP servers manager, over `usecases::mcp_servers`, which also holds the `mcp.json` codec and the merge of its layers with `app.mcp`; the binary's `mcp_control` does the I/O), among others. The binary implements it (`UiController`) on top of the real `AgentService`.

`/` commands are read in `application_core::usecases::commands`: `parse` splits a line in name and argument, `Command::from_line` resolves the aliases (`/h`, `/aparte`, `/volver`...) and the typed arguments (`ResearchCommand`, `ImplementCommand`, `McpCommand`...), and `CATALOG` lists every built-in with its usage and whether the session or the controller runs it (the help and the unknown-command hint read it). The session runs its own commands (`/model`, `/clear`, `/q`...) and passes the rest to `SessionController::run_command(Command)`; `UiController` hands them to `dispatch`, the one `match` from a `Command` to a `CommandHandler` method, which it implements over its flows, MCP servers, plugins and Lua callbacks. The headless research loop reads `/aside` and `/flow` with the same parse. The UI depends only on `application-core` and `domain` (its session and picker tests also use `application`'s file tools, as a dev-dependency).

## A turn: `run_turn`

`AgentService::run_turn` (`crates/app-core/src/usecases/run_turn.rs`) is the agent loop:

```mermaid
sequenceDiagram
    participant UI as UI / headless
    participant S as AgentService
    participant M as LlmPort
    participant H as PluginHost (hooks)
    participant P as PermissionPolicy
    participant A as ApprovalPort
    participant T as Tool
    UI->>S: run_turn(prompt, TurnOptions)
    S->>S: ModelPolicy::resolve(role, override)
    S-->>UI: TurnStarted
    loop until the model asks for no tools
        S->>S: cancelled? 50 calls? spending cap? compact?
        S->>M: stream(history + system + tools)
        M-->>S: TextDelta / ThinkingDelta / ToolUse / Usage
        S-->>UI: BlockAdded, TextDelta, UsageUpdated
        loop each tool_use, in order
            S->>H: before_tool
            H-->>S: Continue / ReplaceInput / Deny
            S->>T: prepare(input) → subject, preview (diff, command)
            S->>P: decide(tool, effect, subject)
            alt Ask
                S-->>UI: ApprovalRequested
                S->>A: request(preview)
                A-->>S: Approve / ApproveAlways / Deny
            end
            S->>T: run
            T-->>S: output (truncated to ~32 KB)
            S->>H: after_tool
            S-->>UI: ToolStatusChanged
        end
        S->>S: tool_results as a user message
    end
    S-->>UI: TurnFinished
```

Each iteration of the loop goes through these steps:

1. **Pre-checks**, in this order:
   - cancellation;
   - the limit of 50 model calls per turn (exceeding it gives `TooManyIterations`);
   - spending cap: if it has been reached, asks through the `ApprovalPort` with the `spend_cap` tool;
   - compaction: if the estimated context exceeds 0.8 × 200,000 tokens, summarizes the old turns with the `compact` role and keeps the last 2.
2. **Request**:
   - the session history plus the turn's messages;
   - the system prompt, marked for prompt caching;
   - the tool definitions, sorted by name, with the last one marked for caching.
3. **Streaming**:
   - text and thinking open blocks and emit deltas;
   - each `tool_use` opens a `ToolCall` block;
   - `Retrying` and `ModelFallback` are forwarded to the UI;
   - `usage` updates the cost and the context estimate.

   If the API replies that the context is too long, the loop compacts and retries once.
4. **No tools**: if the model asked for no tools, the turn ends with its `stop_reason`.
5. **Tools**, one at a time and in order. For each one:
   1. the `before_tool` hook;
   2. `effect`;
   3. `prepare`, which returns the subject and the preview;
   4. the permission policy: `Allow`, `Ask` (which goes through `ApprovalPort`) or `Deny`;
   5. execution;
   6. the output budget;
   7. the `after_tool` hook.

   Denials are returned to the model as a `tool_result` with an error.
6. **Cancellation**: the `CancelToken` races against the stream and against each tool. On cancellation, the running call and the pending ones get "cancelled by user" and the turn ends as `Interrupted`, with the session left consistent.

The permission policy (`domain::permission`) combines the mode (`ask`, `auto-edit`, `plan`) with the tool's effect (`read`, `write`, `execute`, `network`) and with the user's rules:

- a `Deny` rule always wins;
- `AllowAlways` turns an `Ask` into `Allow`;
- a rule matches a tool and a pattern (`RuleMatcher`: exact, path prefix, command prefix compared argument by argument, or any input) and has a scope: `Session` rules are saved with the session in SQLite, `Project` rules in `.crest/permissions.local.toml` through `PermissionStorePort`, loaded into the policy when the workspace opens. `rule_ladder` builds the patterns the approval dialog offers; `usecases::permissions` (`ProjectRules`, `load_rules`, `remove_rule`, `promote_rule`) is behind the "always in project" answer and `/permissions`;
- the subagents' `read_only()` policy denies everything that is not a read.

## Domain events to the UI

The use cases draw nothing: they emit `DomainEvent` (`ports/events.rs`) through the `EventSink`.

| Event | Meaning |
| --- | --- |
| `TurnStarted { model, role, … }` | A turn started with this model. |
| `BlockAdded { block }` / `BlockUpdated { block }` | New block / replacement of the block with the same id. |
| `TextDelta` / `ThinkingDelta { block_id, text }` | Streaming text or thinking. |
| `ToolStatusChanged { block_id, status, output }` | A ToolCall changed status. |
| `ApprovalRequested { request_id, block_id }` | A call is waiting for approval. |
| `UsageUpdated { turn, session, cost_usd }` | Tokens and cost. |
| `ModelFallback { from, to }`, `Retrying { attempt, delay_ms }` | Retries and model changes. |
| `ModeChanged { mode }` | Permission mode (the window emits it when it changes). |
| `TurnFinished { stop_reason }` / `TurnFailed { error }` | End of the turn. |
| `Notice { level, message }` | Notice for the status bar. |
| `ModalOpened { spec }` / `ModalUpdated { id, content }` / `ModalClosed { id }` | A plugin modal (`app.modal.*`), pushed by the Lua host. |
| `SimulationReady { board }` | A simulated Spec (`/simulate`, `simulate_solution`): the window opens its board in a full-size modal. Like the modal events, it is not saved with the timeline. |

```mermaid
flowchart LR
    uc["AgentService / workflows (tokio)"] -->|emit| ts["TimelineSink<br/>(records the timeline)"]
    ts --> cs["ChannelSink<br/>futures::mpsc::unbounded"]
    cs --> consume["Session::consume<br/>(GPUI executor)"]
    consume --> tl["TimelineView"] & st["StatusView"]
    ts --> hs["HeadlessSink (terminal)"]
```

In the window, a single GPUI task consumes the channel. It batches the events already queued and applies them in order to `TimelineState`, which is a pure model tested without a window, and to the status bar. `TimelineSink` applies the same events to another `TimelineState`, which is the one saved with the session.

The Lua host has the front end's sink too (`HostOptions::events`), so `app.modal.*` emit modal events directly from the `crest-lua` thread; they skip `TimelineSink` (modals are not saved) and the session hands them to the `ModalHost` overlay. Before any sink sees them, `ImageGuardSink` (`crates/bin/src/images.rs`) checks every image path in modals and `Custom` blocks with the workspace guard (inside the workspace, not sensitive) and replaces rejected images with a text node. `modal_bounds` (`domain::modal`) is the pure geometry rule the overlay draws with.

## Threads

```mermaid
flowchart LR
    subgraph main["main thread"]
        gpui["GPUI: event loop, views"]
    end
    subgraph tokio["multi-threaded tokio runtime"]
        turns["turns, workflows, adapters<br/>(reqwest, rg/fzf, MCP)"]
        blocking["spawn_blocking:<br/>SQLite, secrets file, /mcp"]
    end
    lua["crest-lua thread<br/>(Lua VM)"]
    gpui -- "UiController: handle.spawn + oneshot" --> turns
    gpui -- "TokioPort (tree, pickers)" --> turns
    turns -- "ChannelSink (events)" --> gpui
    turns -- "UiApproval (request + oneshot)" --> gpui
    turns -- "LuaHandle: std mpsc + oneshot" --> lua
```

- `main.rs` creates a multi-threaded tokio runtime. GPUI runs its own executor on the main thread (`gui::run`).
- `build_app` runs with `handle.block_on` before the window opens.
- Each turn, each workflow line and each command (`/implement`, `/research`, Lua commands) is launched on tokio with `handle.spawn`. GPUI awaits a `oneshot` and never runs tokio futures.
- Tree and picker searches go through `TokioPort`, which runs them on the runtime.
- Approvals travel through a channel to the dialog, and each request carries its own response `oneshot`. If the turn stops waiting (for example, because you cancelled it), the dialog closes.
- The Lua VM lives on its own `std::thread` (`crest-lua`) and serves requests one at a time. `LuaHandle` sends closures and awaits the result without blocking the runtime.
- SQLite and the secrets file run in `spawn_blocking`.
- Headless mode uses `runtime.block_on` on the use case, without GPUI.

## Persistence

The database is a single SQLite file: `$XDG_DATA_HOME/crest/sessions.db` (by default `~/.local/share/crest/sessions.db`). It uses WAL and a 5 s `busy_timeout`, and its migrations are embedded and versioned with `PRAGMA user_version`.

| Migration | Tables | What they store |
| --- | --- | --- |
| `0001_init.sql` | `sessions`, `timeline_blocks`, `permission_rules` | The session (history as JSON), its timeline block by block and its session-scoped rules (project rules live in `.crest/permissions.local.toml`). |
| `0002_turn_count.sql` | `sessions.turn_count` | Number of turns (to list without deserializing). |
| `0003_flow_sessions.sql` | `flow_sessions` | graph-flow checkpoints of both workflows, with optimistic locking by version. |
| `0004_prompt_history.sql` | `sessions.prompt_history` | The lines sent from the prompt, which `Up` brings back. |
| `0005_discovery.sql` | `discoveries`, `discovery_events`, `discovery_artifacts`, `discovery_sources` | The discovery engine: one row per discovery, its append-only event log (judged by the domain before every insert), the texts it produced and the text of every source it read, with hashes. |

- The session is saved after every turn, as `StoredSession { session, timeline, permission_rules }`.
- On startup, `resume_latest` takes the workspace's most recent session (by canonical path), restores its rules and re-emits its timeline.
- Outside SQLite live `mcp-trust.json` (approved MCP servers), the two `mcp.json` (servers saved by the manager, next to each `init.lua`), the project permission rules (`<workspace>/.crest/permissions.local.toml`) and the Specs (`<workspace>/.crest/specs/`).

## Composition root

`crates/bin/src/root.rs::build_app` builds everything, with helpers in `root/` for the model ports (`llm_ports.rs`), the tool registry (`tool_registry.rs`) and the stores and resumed session (`stores.rs`):

1. `WorkspaceGuard::open`: canonicalizes the workspace (if it fails, the error is fatal).
2. Starts `LuaHost` and loads the config. Errors become `Error` blocks and crest carries on with the defaults.
3. Sensitive paths, `RipgrepSearch` and the `rg` and `fzf` checks.
4. API key, `AnthropicLlm` and catalog validation (5 s at most).
5. `SqliteSessionStore`.
6. `ToolRegistry`: file tools, component tools, `task`, `simulate_solution` (over the `Simulator`, which `/simulate` and `--simulate` share), plugin tools and MCP tools (with trust-based admission).
7. Session resume, `AgentService` with compaction, hooks and `CostTracker`.
8. `SqliteFlowStorage`, `ResearchSession` and `ImplementDeps`.

Every non-essential step degrades to a notice: without Lua, without a database or without the catalog, crest starts anyway. Only the workspace and the API key are fatal. In the window, not even a missing API key prevents it from opening: `UnavailableController` answers every prompt with the error.

## Dependency rules

| Layer | May depend on | Forbidden |
| --- | --- | --- |
| `domain` | no crate of the project | I/O crates |
| `application-core` (`crates/app-core`, must be named so) | `domain` | I/O crates, `application`, adapters, `ui` |
| `application` (must be named so) | `application-core`, `domain` | I/O crates, adapters, `ui` |
| `application-testing` (`crates/app-testing`, must be named so) | `application-core`, `domain` | everything else; only usable in `[dev-dependencies]` |
| adapters | `application-core`, `application`, `domain`, `platform`, `adapter-support` | other adapters, `ui` |
| `adapter-support` (`crates/adapters/support`, must be named so) | `application-core`, `domain`, `platform` | `application`, adapters, `ui` |
| `ui` | `application-core`, `domain`, `platform`; `application` only in `[dev-dependencies]` | adapters |
| `platform` (`crates/platform`) | no crate of the project | everything internal |
| `bin` | everything | — |

`platform` is the operating-system glue several outer crates need (spawning and killing processes, `PATH` lookup with `PATHEXT`, crest's config and data directories, the Windows console, and the secrets in an encrypted file, each read once per process). It only uses `std`, `dirs`, `aws-lc-rs`, `serde_json` and `windows-sys`, and is the one crate allowed `unsafe` (two Win32 console calls).

The I/O crates that `domain`, `application-core` and `application` cannot use (in normal and build dependencies) are:

`tokio`, `reqwest`, `reqwest-eventsource`, `hyper`, `gpui`, `gpui-component`, `mlua`, `rusqlite`, `sqlx`, `rmcp`, `notify`, `opentelemetry*` and `tracing-opentelemetry`.

`application-core` and `application` use `tokio` only in their dev-dependencies (for the tests).

`scripts/check-arch.sh` (`make arch`) enforces these rules:

- It reads `cargo metadata --no-deps --offline` with `jq`.
- It classifies each crate by its manifest path. A path that fits no layer is an error.
- It checks internal dependencies, including dev and build ones.
- It requires the `crates/app-core` package to be named `application-core` and the `crates/app` package to be named `application`.
- It exits with 0 if all is well, 1 if there are violations and 2 on misuse.
- It works with Bash 3.2. `make test-arch` tests it against the workspaces in `tests/arch/fixtures/`.
