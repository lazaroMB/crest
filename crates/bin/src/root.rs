//! The composition root: builds every adapter and wires them into the
//! [`AgentService`]. This is the only place that knows them all.
//!
//! [`build_app`] takes the parsed [`Config`], the [`Frontend`] that shows
//! events and answers approvals (the terminal in headless mode, the UI
//! later) and [`Overrides`] that replace external services in tests (the
//! model above all, see `tests/it/headless_demo.rs`).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::instructions::FileInstructions;
use crate::research::Research;
use crate::skills::FileSkills;
use adapter_fs::guard::canonical_root;
use adapter_fs::{LocalFs, WorkspaceGuard};
use adapter_lua::{HostOptions, LuaHost, default_sources};
use adapter_store::{SqliteDiscoveryStore, SqliteFlowStorage};
use adapter_telemetry::TracingTelemetry;
use anyhow::{Context as _, anyhow};
use application::cost::CostTracker;
use application::flows::discovery::lock::{DiscoveryLock, LockedFs};
use application::flows::implement::graph::{ImplementSession, plan_path};
use application::flows::implement::node::{AgentKit, ImplementDeps};
use application::flows::research::agents::ExplorePorts;
use application::flows::research::graph::ResearchWorkspace;
use application::ports::approval::ApprovalPort;
use application::ports::events::{DomainEvent, EventSink, NoticeLevel};
use application::ports::form::FormPort;
use application::ports::formats::FormatsPort;
use application::ports::fs::FileSystemPort;
use application::ports::instructions::InstructionsPort;
use application::ports::llm::{LlmPort, ModelCatalogPort};
use application::ports::plugin::{
    AppOptions, CommandSpec, ConfigSources, HookSpec, KeymapSpec, McpServerSpec,
    PluginCapabilities, PluginHostPort, PluginToolSpec,
};
use application::ports::search::{ContentSearchPort, FileSearchPort};
use application::ports::shell::ShellPort;
use application::ports::skills::SkillsPort;
use application::ports::store::{SessionStorePort, StoreError, StoredSession};
use application::ports::telemetry::TelemetryPort;
use application::ports::web::WebPort;
use application::tools::components::COMPONENT_TOOLS_PROMPT;
use application::tools::compute::{COMPUTE_TOOLS_PROMPT, ComputeToolPorts};
use application::tools::docs::DOC_TOOLS_PROMPT;
use application::tools::form::FORM_TOOL_PROMPT;
use application::tools::formats::FORMAT_TOOLS_PROMPT;
use application::tools::ghs::GHS_TOOL_PROMPT;
use application::tools::web::WEB_TOOLS_PROMPT;
use application::usecases::agents::AgentInbox;
use application::usecases::approval::lock_permissions;
use application::usecases::background::{AgentRunner, GeneralKit};
use application::usecases::compact::CompactionPolicy;
use application::usecases::docs::DocService;
use application::usecases::run_turn::{AgentDeps, AgentService, SharedPermissions, TurnOptions};
use application::usecases::simulate::Simulator;
use domain::block::Block;
use domain::conversation::Session;
use domain::model::{ModelPolicy, ModelRole, ProviderId};
use domain::permission::PermissionMode;
use domain::workspace::WorkspaceRoot;
use ui::timeline::TimelineState;

use crate::args::Args;
use crate::images::{ImageGuardSink, SharedGuard};
use crate::mcp::{self, McpServers, TrustOptions};
use crate::permissions;
use crate::plugin_trust;
use crate::preferences::{self, Preferences};
use crate::research;
use crate::startup::{self};

pub(crate) mod chat_home;
pub(crate) mod docs;
mod llm_ports;
mod session_roots;
mod stores;
mod tool_registry;

use llm_ports::{Models, resolve_models};
use session_roots::open_session;
use stores::{Checkpoint, Resumed, open_flow_storage, open_store};
use tool_registry::{ToolInputs, Tools, register_tools};

/// What the command line decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Workspace directory, not canonicalized yet.
    pub workspace: PathBuf,
    /// Initial permission mode.
    pub mode: PermissionMode,
    /// `--model`: alias, role or id for the turns.
    pub model: Option<String>,
    /// `--trust-mcp`: workspace MCP servers approved on this run.
    pub trust_mcp: Vec<String>,
    /// `--trust-plugin`: plugins whose capabilities are approved on this
    /// run.
    pub trust_plugins: Vec<String>,
    /// Resume the latest session of the workspace: the window does unless
    /// `--new`, headless only with `--continue`.
    pub resume: bool,
    /// A stored session to open instead of the latest one. `None` follows
    /// [`Self::resume`].
    pub session_id: Option<String>,
    /// The project a new chat joins (its id). The workspace is then the
    /// project's first directory.
    pub project: Option<String>,
}

impl Config {
    /// The config of `args`; the workspace defaults to the current
    /// directory.
    ///
    /// # Errors
    ///
    /// When no directory is given and the current one cannot be read.
    pub fn from_args(args: &Args) -> anyhow::Result<Self> {
        let workspace = match args.workspace_dir() {
            Some(dir) => dir.clone(),
            None => std::env::current_dir().context("cannot read the current directory")?,
        };
        Ok(Self::for_workspace(args, workspace))
    }

    /// The config the window starts with: the workspace of `args`, or a
    /// new chat with no directory when it names none.
    #[must_use]
    pub fn for_window(args: &Args) -> Self {
        match args.workspace_dir() {
            Some(dir) => Self::for_workspace(args, dir.clone()),
            None => Self::standalone(args),
        }
    }

    /// The config of `args` over the workspace `workspace` (a project
    /// chosen in the picker).
    #[must_use]
    pub fn for_workspace(args: &Args, workspace: PathBuf) -> Self {
        Self {
            workspace,
            mode: args.mode.unwrap_or_default(),
            model: args.model.clone(),
            trust_mcp: args.trust_mcp.clone(),
            trust_plugins: args.trust_plugin.clone(),
            resume: if args.headless.is_some() {
                args.continue_session
            } else {
                !args.new
            },
            session_id: None,
            project: None,
        }
    }

    /// The config of a chat without a directory: an empty workspace.
    #[must_use]
    pub fn standalone(args: &Args) -> Self {
        let mut config = Self::for_workspace(args, PathBuf::new());
        config.resume = false;
        config
    }

    /// Whether this is a chat without a directory.
    #[must_use]
    pub fn is_standalone(&self) -> bool {
        self.workspace.as_os_str().is_empty()
    }
}

/// Where events go and who approves actions.
#[derive(Clone)]
pub struct Frontend {
    /// Shows the domain events.
    pub events: Arc<dyn EventSink>,
    /// Answers approval requests.
    pub approval: Arc<dyn ApprovalPort>,
    /// Shows the forms of `ask_user` and returns the answers.
    pub form: Arc<dyn FormPort>,
}

/// Replacements of the external services, for tests.
#[derive(Default, Clone)]
pub struct Overrides {
    /// The model; when set, no API key is needed and, unless `catalog` is
    /// set too, the models are not validated.
    pub llm: Option<Arc<dyn LlmPort>>,
    /// The model catalog.
    pub catalog: Option<Arc<dyn ModelCatalogPort>>,
    /// Config files instead of `~/.config/crest` and `<ws>/.crest`.
    pub config_sources: Option<ConfigSources>,
    /// Session database instead of the default one.
    pub db_path: Option<PathBuf>,
    /// Store of approved workspace MCP servers instead of the default one.
    pub mcp_trust_path: Option<PathBuf>,
    /// Store of approved plugin capabilities instead of the default one.
    pub plugin_trust_path: Option<PathBuf>,
    /// The web instead of curl (still subject to `app.opt.web.enabled`).
    pub web: Option<Arc<dyn WebPort>>,
    /// The decision model instead of Clef (still subject to
    /// `app.opt.decision.enabled`).
    pub decision: Option<Arc<dyn application::ports::decision::DecisionPort>>,
    /// Where `/login` checks and stores the API key, instead of the
    /// Anthropic API and crest's secrets file.
    pub api_keys: Option<Arc<dyn application::ports::credentials::ApiKeyPort>>,
    /// The preferences file (last `/login`, models picked with `/model`)
    /// instead of the one in crest's data directory.
    pub preferences_path: Option<PathBuf>,
    /// The `AGENTS.md` and `CLAUDE.md` files instead of those on disk.
    /// Without it, `config_sources` set means no user-level files beyond
    /// an `AGENTS.md` beside its global `init.lua`.
    pub instructions: Option<Arc<dyn InstructionsPort>>,
    /// The skills instead of those on disk. Without it, `config_sources`
    /// set means no user-level skills beyond those beside its global
    /// `init.lua`.
    pub skills: Option<Arc<dyn SkillsPort>>,
}

/// No API key of any provider in the environment nor in the secrets file; the
/// window then opens the `/login` dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MissingApiKey;

impl std::fmt::Display for MissingApiKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(
            "no model provider has an API key: run /login in the window, or export \
             ANTHROPIC_API_KEY or OPENCODE_API_KEY (or store it with `crest secret set <NAME>`)",
        )
    }
}

impl std::error::Error for MissingApiKey {}

/// Records the timeline of the session while forwarding every event.
struct TimelineSink {
    timeline: Arc<Mutex<TimelineState>>,
    inner: Arc<dyn EventSink>,
}

impl EventSink for TimelineSink {
    fn emit(&self, event: DomainEvent) {
        self.timeline
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .apply(&event);
        self.inner.emit(event);
    }
}

/// Output of the `/!` commands waiting for the next prompt.
pub type SharedShellContext = Arc<Mutex<Vec<String>>>;

/// Everything a front end needs to run turns.
pub struct App {
    /// The agent.
    pub service: AgentService,
    /// The subagents (`/agent`, `task`, forked skills) and their reports.
    pub agents: Arc<AgentRunner>,
    /// The current session: the latest one of the workspace when resumed,
    /// otherwise a new one.
    pub session: Session,
    /// Options of each turn (`main` role and the `--model` override).
    pub turn_options: TurnOptions,
    /// Canonical workspace root.
    pub workspace: WorkspaceRoot,
    /// Startup warnings, also emitted as `Notice` events.
    pub warnings: Vec<String>,
    /// Problems of the config files (`file:line: message`), also emitted as
    /// `Error` blocks; crest runs without what those files define.
    pub config_errors: Vec<String>,
    /// The MCP servers that were started, if any.
    pub mcp: Option<McpServers>,
    /// Reads the workspace's files with the guard of the file tools
    /// (`/open @path`).
    pub fs: Arc<dyn FileSystemPort>,
    /// File search of the workspace (rg/fzf), for the tree and pickers.
    pub file_search: Arc<dyn FileSearchPort>,
    /// Text search of the workspace (rg), for the `<leader>fg` picker.
    pub content_search: Arc<dyn ContentSearchPort>,
    /// Runs programs in the workspace: `/!cmd` and the git state of the
    /// status bar.
    pub shell: Arc<dyn ShellPort>,
    /// Output of the `/!` commands run since the last prompt; it goes to
    /// the model with the next one. Shared so a `/!` run during a turn does
    /// not wait for it.
    pub shell_context: SharedShellContext,
    /// The Lua host that runs the callbacks of keymaps and commands, if Lua
    /// started.
    pub plugins: Option<Arc<dyn PluginHostPort>>,
    /// Keymaps of `init.lua` and `keymap.toml`, in the order to apply
    /// them.
    pub keymaps: Vec<KeymapSpec>,
    /// Commands of `init.lua` (`:name args`).
    pub commands: Vec<CommandSpec>,
    /// Options of `app.opt`.
    pub options: AppOptions,
    /// The themes `app.opt.theme` and `/theme` can name.
    pub themes: application::theme::ThemeCatalog,
    /// MCP servers declared in the config, started or not.
    pub mcp_specs: Vec<McpServerSpec>,
    /// Store of approved workspace MCP servers, if there is one.
    pub mcp_trust_path: Option<PathBuf>,
    /// The `mcp.json` files the MCP servers manager writes.
    pub mcp_config: crate::mcp_config::McpConfigPaths,
    /// Capability declarations of the config and plugins.
    pub plugin_capabilities: Vec<PluginCapabilities>,
    /// The declarations granted now (`/plugin trust` adds to them).
    pub plugin_grants: Arc<Mutex<Vec<PluginCapabilities>>>,
    /// Store of approved plugin capabilities, if there is one.
    pub plugin_trust_path: Option<PathBuf>,
    /// Tools of the plugins (registered in the agent when Lua started).
    pub plugin_tools: Vec<PluginToolSpec>,
    /// Hooks of the plugins, in the order they run.
    pub hooks: Vec<HookSpec>,
    /// The config files that were loaded.
    pub config_sources: ConfigSources,
    /// Database of sessions and flows, when known.
    pub db_path: Option<PathBuf>,
    /// The decision model (Clef), when it has credentials.
    pub decider: application::decide::Decider,
    /// The provider of model ids without prefix (see
    /// [`application::providers::effective_default`]).
    pub default_provider: ProviderId,
    /// The preferences file `/login` and `/model` write, if there is one.
    pub preferences_path: Option<PathBuf>,
    /// The models of every provider with a key, for the `/model` picker.
    pub catalog: Option<Arc<dyn ModelCatalogPort>>,
    models: ModelPolicy,
    events: Arc<dyn EventSink>,
    timeline: Arc<Mutex<TimelineState>>,
    prompt_history: SharedPromptHistory,
    store: Option<Arc<dyn SessionStorePort>>,
    /// The chats' documents, when a store opened: the agent's `doc_*` tools
    /// and the window's panel share it.
    pub docs: Option<Arc<DocService>>,
    implement: ImplementDeps,
    flow_storage: Option<Arc<SqliteFlowStorage>>,
    /// The research flow of the workspace (`/research`), when the flow
    /// store opened.
    pub research: Option<Research>,
    /// Simulates the solution of a Spec (`/simulate`, `--simulate`, the
    /// `simulate_solution` tool).
    pub simulator: Simulator,
    /// The statistics engine with the file port and blocking pool it runs
    /// on: the `stats_*` tools, Lua's `app.compute` and Recompute.
    pub compute: ComputeToolPorts,
    /// The file-format parsers of the `show_*` tools; `/open` tessellates
    /// STEP parts with them.
    pub formats: Arc<dyn FormatsPort>,
}

/// The lines sent from the prompt in the session, oldest first; the UI adds
/// to them as they are sent and they are saved with the session.
pub type SharedPromptHistory = Arc<Mutex<Vec<String>>>;

impl std::fmt::Debug for App {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("App")
            .field("workspace", &self.workspace)
            .field("warnings", &self.warnings)
            .finish_non_exhaustive()
    }
}

impl App {
    /// Emits an event to the front end (and records it in the timeline
    /// that is saved).
    pub fn emit(&self, event: DomainEvent) {
        self.events.emit(event);
    }

    /// The sink of the front end (recording the saved timeline).
    #[must_use]
    pub fn events(&self) -> Arc<dyn EventSink> {
        Arc::clone(&self.events)
    }

    /// Emits a warning to the front end.
    pub fn warn(&self, message: impl Into<String>) {
        self.emit(DomainEvent::Notice {
            level: NoticeLevel::Warning,
            message: message.into(),
        });
    }

    /// The model policy the agent resolves models with.
    #[must_use]
    pub fn model_policy(&self) -> &ModelPolicy {
        &self.models
    }

    /// Replaces the session with a new, empty one (`/clear`). The old one
    /// stays in the store.
    pub fn new_session(&mut self) {
        // The new chat stays where the old one was: in its project, or in none.
        let mut fresh = Session::new(self.session.workspace_root.clone(), now_ms());
        fresh.project_id = self.session.project_id;
        self.session = fresh;
        *self.timeline.lock().unwrap_or_else(PoisonError::into_inner) = TimelineState::new();
        self.prompt_history
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    /// The blocks of the session's timeline, including those of a resumed
    /// session.
    #[must_use]
    pub fn timeline_blocks(&self) -> Vec<Block> {
        self.timeline
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entries()
            .iter()
            .map(|entry| entry.block.clone())
            .collect()
    }

    /// The session as it would be stored: history, timeline and the
    /// "allow always" rules granted so far.
    #[must_use]
    pub fn stored_session(&self) -> StoredSession {
        let prompt_history = self.prompt_history().clone();
        let mut session = self.session.clone();
        session.title = session_title(session.title.as_deref(), &prompt_history);
        StoredSession {
            session,
            timeline: self.timeline_blocks(),
            permission_rules: lock_permissions(self.service.permissions()).rules.clone(),
            prompt_history,
        }
    }

    /// Saves the session; without a store this does nothing.
    ///
    /// # Errors
    ///
    /// The store's error.
    pub async fn save(&self) -> Result<(), StoreError> {
        match &self.store {
            Some(store) => store.save(self.stored_session()).await,
            None => Ok(()),
        }
    }

    /// The lines sent from the prompt in the session, oldest first.
    pub fn prompt_history(&self) -> std::sync::MutexGuard<'_, Vec<String>> {
        self.prompt_history
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The prompt history shared with the UI, which adds the sent lines.
    #[must_use]
    pub fn shared_prompt_history(&self) -> &SharedPromptHistory {
        &self.prompt_history
    }

    /// The permission policy shared with the agent.
    #[must_use]
    pub fn permissions(&self) -> &SharedPermissions {
        self.service.permissions()
    }

    /// The plan of the last implementation of the workspace, if it stopped
    /// before the end: what `/implement resume` continues.
    pub async fn pending_implementation(&self) -> Option<String> {
        let storage = self.flow_storage.clone()?;
        ImplementSession::pending(storage, self.workspace.as_path())
            .await
            .ok()
            .flatten()
            .map(|(plan, _)| plan)
    }

    /// Opens the implementation flow of the plan named by `target` (a Spec
    /// folder, its name or a `plan.json`; see [`plan_path`]), resuming it
    /// if it stopped before the end. Its checkpoints go to the SQLite flow
    /// store; nothing runs yet.
    ///
    /// # Errors
    ///
    /// A target outside the workspace, no flow store, or a storage error.
    pub async fn open_implementation(&self, target: &str) -> anyhow::Result<ImplementSession> {
        let path = plan_path(self.workspace.as_path(), target)?;
        let storage = self
            .flow_storage
            .clone()
            .ok_or_else(|| anyhow!("nowhere to save the flow: the crest database did not open"))?;
        Ok(ImplementSession::open(self.implement.clone(), storage, path).await?)
    }
}

/// Builds the app over `config`.
///
/// # Errors
///
/// Configuration errors that make running impossible: a workspace that
/// cannot be opened, or no API key when the real model is used. Everything
/// else becomes a warning.
pub async fn build_app(
    config: &Config,
    frontend: Frontend,
    overrides: Overrides,
) -> anyhow::Result<App> {
    let standalone = config.is_standalone();
    let workspace = chat_home::workspace(config, overrides.db_path.as_deref());
    let root = canonical_root(&workspace)
        .map_err(|err| anyhow!("cannot open the workspace {}: {err}", workspace.display()))?;
    // The session's other directories join once it is known (below); until
    // then the opened directory is the only root.
    let guard = WorkspaceGuard::new(chat_home::roots(standalone, &root));
    // Image files named by plugins are checked like the file tools' paths;
    // the configured sensitive-path rules replace the defaults below.
    let image_guard: SharedGuard = Arc::new(RwLock::new(guard.clone()));

    let timeline = Arc::new(Mutex::new(TimelineState::new()));
    // Startup problems go straight to the front end: they belong to this
    // run, not to the saved timeline of the session.
    let startup_events = Arc::clone(&frontend.events);
    let events: Arc<dyn EventSink> = Arc::new(ImageGuardSink::new(
        Arc::new(TimelineSink {
            timeline: Arc::clone(&timeline),
            inner: frontend.events,
        }),
        Arc::clone(&image_guard),
    ));
    let mut warnings = Vec::new();

    let lua_options = HostOptions {
        workspace: Some(root.as_path().to_path_buf()),
        // Plugin modals belong to this run, not to the saved timeline.
        events: Some(Arc::new(ImageGuardSink::new(
            Arc::clone(&startup_events),
            Arc::clone(&image_guard),
        ))),
        ..HostOptions::default()
    };
    let plugins = match LuaHost::spawn(lua_options) {
        Ok(handle) => Some(Arc::new(handle)),
        Err(err) => {
            warnings.push(format!("Lua unavailable: {err}"));
            None
        }
    };
    let sources = overrides
        .config_sources
        .clone()
        .unwrap_or_else(|| default_sources(root.as_path()));
    let host = plugins.as_deref().map(|h| h as &dyn PluginHostPort);
    let config_sources = sources.clone();
    let (mut loaded, config_warnings) = startup::load_config(host, sources).await;
    warnings.extend(config_warnings);
    let ws = (!standalone).then(|| root.as_path().to_path_buf());
    let user_dirs = match &overrides.config_sources {
        // Tests with their own config do not read the user's files.
        Some(sources) => (
            None,
            sources
                .global
                .as_deref()
                .and_then(Path::parent)
                .map(Path::to_path_buf),
        ),
        None => (platform::dirs::home_dir(), platform::dirs::config_dir()),
    };
    let instructions = match &overrides.instructions {
        Some(port) => Arc::clone(port),
        None => {
            let ws = ws.clone();
            let user_dirs = user_dirs.clone();
            tokio::task::spawn_blocking(move || {
                let port = FileInstructions::new(ws.as_deref(), user_dirs.0, user_dirs.1);
                // Read now: the first turn finds them loaded, and their
                // problems join the startup warnings.
                let _ = port.base();
                Arc::new(port) as Arc<dyn InstructionsPort>
            })
            .await
            .context("reading AGENTS.md")?
        }
    };
    warnings.extend(instructions.warnings());
    let skills = match &overrides.skills {
        Some(port) => Arc::clone(port),
        None => tokio::task::spawn_blocking(move || {
            let port = FileSkills::new(ws.as_deref(), user_dirs.0, user_dirs.1);
            let _ = port.list();
            Arc::new(port) as Arc<dyn SkillsPort>
        })
        .await
        .context("reading the skills")?,
    };
    warnings.extend(skills.warnings());
    // The servers the MCP servers manager saved, merged with `app.mcp`.
    let mcp_config = crate::mcp_config::McpConfigPaths::from_sources(&config_sources);
    let (json_global, json_workspace, json_warnings) = {
        let paths = mcp_config.clone();
        tokio::task::spawn_blocking(move || paths.load_all())
            .await
            .unwrap_or_default()
    };
    warnings.extend(json_warnings);
    let (mcp_servers, merge_warnings) = application::usecases::mcp_servers::merge_layers(
        std::mem::take(&mut loaded.mcp_servers),
        json_global,
        json_workspace,
    );
    loaded.mcp_servers = mcp_servers;
    warnings.extend(merge_warnings);
    let (keymaps, keymap_warnings) =
        crate::keys::with_keymap_files(std::mem::take(&mut loaded.keymaps), &config_sources);
    loaded.keymaps = keymaps;
    warnings.extend(keymap_warnings);
    let plugin_trust = plugin_trust::TrustOptions {
        store: overrides
            .plugin_trust_path
            .clone()
            .or_else(plugin_trust::default_trust_path),
        trust_now: config.trust_plugins.clone(),
    };
    let (granted, grant_warnings) =
        plugin_trust::start(host, &loaded.plugin_capabilities, &plugin_trust).await;
    warnings.extend(grant_warnings);
    let (rules, rules_warning) = startup::sensitive_rules(&loaded);
    warnings.extend(rules_warning);
    let guard = guard.with_sensitive_rules(rules.clone());
    *image_guard.write().unwrap_or_else(PoisonError::into_inner) = guard.clone();

    let search = chat_home::search(standalone, &root).with_sensitive_rules(rules.clone());

    // The steps below do not depend on each other: they run together, and
    // their warnings are added in a fixed order afterwards. Files are read
    // on the blocking pool; the secrets file in one task (see
    // `SecretsWanted::read`).
    // A scripted model (tests) only sees the preferences it is given.
    let preferences_path = overrides.preferences_path.clone().or_else(|| {
        overrides
            .llm
            .is_none()
            .then(preferences::default_path)
            .flatten()
    });
    let preferences_task = tokio::task::spawn_blocking({
        let path = preferences_path.clone();
        move || path.as_deref().map(Preferences::load)
    });
    let store_task = tokio::task::spawn_blocking({
        let path = overrides.db_path.clone();
        move || open_store(path.as_deref())
    });
    let wanted = startup::SecretsWanted {
        models: overrides.llm.is_none(),
        ..startup::SecretsWanted::for_options(
            &loaded.options,
            overrides.decision.as_ref(),
            overrides.web.as_ref(),
        )
    };
    let secrets_task = tokio::task::spawn_blocking(move || wanted.read());
    let (tool_report, secrets) = tokio::join!(search.check_tools(), secrets_task);
    let secrets = secrets.context("reading the API keys")?;
    if overrides.llm.is_none() && secrets.anthropic.is_none() && secrets.opencode.is_none() {
        return Err(MissingApiKey.into());
    }
    warnings.extend(tool_report.problems());

    let mcp_trust = TrustOptions {
        store: overrides
            .mcp_trust_path
            .clone()
            .or_else(mcp::default_trust_path),
        trust_now: config.trust_mcp.clone(),
    };
    let startup::StartupSecrets {
        anthropic,
        opencode,
        decision: decision_secrets,
        brave,
        unreadable,
    } = secrets;
    if unreadable {
        warnings.push(format!(
            "{}; run /login to store them again",
            startup::UNREADABLE_SECRETS
        ));
    }
    let models = resolve_models(
        preferences_task,
        &overrides,
        &loaded,
        preferences_path.as_deref(),
        (anthropic, opencode),
    );
    let mcp_servers = mcp::connect(
        loaded.mcp_servers.clone(),
        root.as_path(),
        &mcp_trust,
        mcp::READY_TIMEOUT,
        Some(Arc::clone(&events)),
    );
    let (models, (web, web_warnings), (connected_mcp, mcp_warnings), store) = tokio::join!(
        models,
        startup::web_tools(&loaded.options, overrides.web.clone(), brave),
        mcp_servers,
        store_task,
    );
    let Models {
        llm,
        catalog,
        default_provider,
        policy,
        warnings: model_warnings,
    } = models?;
    warnings.extend(model_warnings);
    let catalog_for_picker = catalog;

    let store = match store.context("opening the session store")? {
        Ok(store) => Some(Arc::new(store) as Arc<dyn SessionStorePort>),
        Err(err) => {
            warnings.push(format!("the session will not be saved: {err}"));
            None
        }
    };

    // A project session opens with all the directories its project has now;
    // a project that gains or loses one later reaches the sessions already
    // open the next time they open.
    let db_path = overrides
        .db_path
        .clone()
        .or_else(adapter_store::path::default_db_path);
    let docs = store.as_ref().map(|store| {
        docs::doc_service(Arc::clone(store), db_path.as_deref(), Some(root.as_path()))
    });
    let opened = open_session(store.as_ref(), docs.as_deref(), config, &root, &timeline).await;
    warnings.extend(opened.warnings);
    let permissions = opened.permissions;
    let Resumed {
        session,
        notice: resumed_notice,
        prompt_history,
        ..
    } = opened.resumed;
    // The searches, the file tree and the `@` list span every directory too.
    let search = search.with_roots(&opened.roots);
    let guard = WorkspaceGuard::new(opened.roots).with_sensitive_rules(rules);
    *image_guard.write().unwrap_or_else(PoisonError::into_inner) = guard.clone();

    let search = Arc::new(search);
    let file_search: Arc<dyn FileSearchPort> = search.clone();
    let content_search: Arc<dyn ContentSearchPort> = search.clone();
    let fs: Arc<dyn FileSystemPort> = Arc::new(LocalFs::new(guard));
    // The tools' file port refuses to change the folder of an open
    // discovery; the engine writes it through `fs` itself.
    let discovery_lock = DiscoveryLock::new();
    let tool_fs: Arc<dyn FileSystemPort> =
        Arc::new(LockedFs::new(Arc::clone(&fs), discovery_lock.clone()));
    let (themes, theme_warnings) =
        startup::theme_catalog(config_sources.global.as_deref(), &loaded.themes);
    warnings.extend(theme_warnings);
    let (line_shell, shell_warning) = startup::line_shell(&loaded.options);
    warnings.extend(shell_warning);
    let shell: Arc<dyn ShellPort> =
        Arc::new(chat_home::shell(standalone, &root).with_line_shell(line_shell));
    let telemetry: Arc<dyn TelemetryPort> = Arc::new(TracingTelemetry::new());
    warnings.extend(web_warnings);
    let (decider, decider_warnings) = startup::decider(
        &loaded.options,
        overrides.decision.clone(),
        decision_secrets,
    );
    warnings.extend(decider_warnings);
    let (redactor, privacy_warning) = startup::redactor(&loaded.options);
    warnings.extend(privacy_warning);
    let (rewriter, rtk_warning) = startup::rtk(&loaded.options, &root);
    warnings.extend(rtk_warning);
    // The agent of forked skills, built with the chat's once it exists.
    let agent_runner: Arc<std::sync::OnceLock<Arc<AgentRunner>>> = Arc::default();
    let Tools {
        mut tools,
        explore,
        compute,
        formats,
        simulator,
    } = register_tools(
        ToolInputs {
            redactor,
            search,
            fs: Arc::clone(&fs),
            tool_fs: Arc::clone(&tool_fs),
            shell: Arc::clone(&shell),
            rewriter,
            form: Arc::clone(&frontend.form),
            plugins: &plugins,
            web: &web,
            llm: Arc::clone(&llm),
            telemetry: Arc::clone(&telemetry),
            policy: &policy,
            file_search: Arc::clone(&file_search),
            events: Arc::clone(&events),
            plugin_tools: &loaded.tools,
            docs: docs.clone(),
            instructions: Arc::clone(&instructions),
            skills: Arc::clone(&skills),
            permissions: Arc::clone(&permissions),
            runner: Arc::clone(&agent_runner),
        },
        &mut warnings,
    )
    .await?;

    let mcp_trust_path = mcp_trust.store;
    let mcp = connected_mcp.map(|(servers, source)| {
        tools.add_source(source);
        servers
    });
    warnings.extend(mcp_warnings);

    // The project's rules join the restored session ones; "always in
    // project" answers are written back to the same file.
    let (project_rules, project_warnings) =
        permissions::open_project_rules(root.as_path(), &permissions).await;
    warnings.extend(project_warnings);
    let deps = AgentDeps {
        llm,
        events: Arc::clone(&events),
        approval: frontend.approval,
        telemetry,
    };
    let models = policy.clone();
    let mut kit = AgentKit::new(
        deps.clone(),
        tools.clone(),
        policy.clone(),
        Arc::clone(&permissions),
    );
    kit.system_prompt = chat_home::prompt(standalone, &root);
    kit.instructions = Some(Arc::clone(&instructions));
    kit.project_rules = Some(project_rules.clone());
    let implement = ImplementDeps::new(Arc::clone(&events), Arc::clone(&fs), Arc::clone(&shell))
        .with_agent(kit)
        .with_decider(decider.clone());
    let flow_storage = match open_flow_storage(overrides.db_path.as_deref()) {
        Ok(storage) => Some(Arc::new(storage)),
        Err(err) => {
            warnings.push(format!("flows will not be saved: {err}"));
            None
        }
    };
    // Built before the research flow, which prices its stages with it.
    let cost_tracker = CostTracker::from_options(&loaded.options);
    let pricing = cost_tracker
        .as_ref()
        .map(|tracker| tracker.pricing().clone())
        .unwrap_or_default();
    let (research_engine, engine_warning) = crate::discovery::Engine::from_options(&loaded.options);
    warnings.extend(engine_warning);
    let research = match &flow_storage {
        Some(storage) => {
            let parts = research::ResearchParts {
                agent: deps.clone(),
                tools: tools.clone(),
                permissions: Arc::clone(&permissions),
                project_rules: project_rules.clone(),
                models: policy.clone(),
                explore: ExplorePorts {
                    llm: Arc::clone(&deps.llm),
                    telemetry: Arc::clone(&deps.telemetry),
                    models: policy.clone(),
                    file_search: Arc::clone(&file_search),
                    content_search: Arc::clone(&content_search),
                    fs: Arc::clone(&fs),
                    shell: Some(Arc::clone(&shell)),
                    extra_tools: Vec::new(),
                    activity: Arc::clone(&events),
                    web: web.clone(),
                },
                workspace: ResearchWorkspace {
                    fs: Arc::clone(&fs),
                    search: Arc::clone(&file_search),
                },
                system_prompt: chat_home::prompt(standalone, &root),
                instructions: Arc::clone(&instructions),
                root: root.clone(),
                storage: Arc::clone(storage),
                decider: decider.clone(),
                pricing,
                discovery: Arc::new(SqliteDiscoveryStore::sharing(storage)),
                lock: discovery_lock.clone(),
                engine: research_engine,
                web: web.as_ref().map(|w| Arc::clone(&w.web)),
            };
            match research::build(parts) {
                Ok(session) => Some(session),
                Err(err) => {
                    warnings.push(format!("research flow unavailable: {err:#}"));
                    None
                }
            }
        }
        None => None,
    };
    let research_notice = match &research {
        Some(session) => research::pending_notice(session).await,
        None => None,
    };
    let implement_notice = match &flow_storage {
        Some(storage) => ImplementSession::pending(Arc::clone(storage) as _, root.as_path())
            .await
            .ok()
            .flatten()
            .map(|(plan, _)| {
                format!("the implementation of {plan} is pending; `/implement resume` continues it")
            }),
        None => None,
    };
    let mut prompt = chat_home::prompt(standalone, &root);
    if web.is_some() {
        prompt.push_str("\n\n");
        prompt.push_str(WEB_TOOLS_PROMPT);
        prompt.push_str("\n\n");
        prompt.push_str(GHS_TOOL_PROMPT);
    }
    if docs.is_some() {
        prompt.push_str("\n\n");
        prompt.push_str(DOC_TOOLS_PROMPT);
    }
    let prompt_history = Arc::new(Mutex::new(prompt_history));
    // Subagents: `task` and forked skills wait on them or send them to the
    // background, as `/agent` does; their reports reach the chat through
    // the inbox.
    let inbox = AgentInbox::new();
    let agents = Arc::new(AgentRunner::new(
        explore,
        Arc::clone(&events),
        Arc::clone(&deps.approval),
        inbox.clone(),
        if standalone {
            String::new()
        } else {
            root.as_path().display().to_string()
        },
    ));
    agents.set_general(GeneralKit {
        deps: deps.clone(),
        tools: tools.clone(),
        models: policy.clone(),
        permissions: Arc::clone(&permissions),
        system_prompt: prompt.clone(),
        instructions: Some(Arc::clone(&instructions)),
        skills: Some(Arc::clone(&skills)),
        project_rules: Some(project_rules.clone()),
    });
    let _ = agent_runner.set(Arc::clone(&agents));
    let mut service = AgentService::new(deps, tools, policy, Arc::clone(&permissions))
        .with_inbox(inbox)
        .with_system_prompt(prompt)
        .with_instructions(Arc::clone(&instructions))
        .with_skills(Arc::clone(&skills))
        .with_compaction(CompactionPolicy::default())
        .with_decider(decider.clone())
        .with_project_rules(project_rules);
    if let Some(store) = &store {
        service = service.with_checkpoint(Arc::new(Checkpoint {
            store: Arc::clone(store),
            timeline: Arc::clone(&timeline),
            permissions: Arc::clone(&permissions),
            prompt_history: Arc::clone(&prompt_history),
        }));
    }
    let plugins = plugins.map(|host| host as Arc<dyn PluginHostPort>);
    if let Some(host) = &plugins {
        service = service.with_plugin_host(Arc::clone(host));
    }
    // The spending cap asks through the front end's approval port.
    match cost_tracker {
        Ok(tracker) => service = service.with_cost_tracker(tracker),
        Err(err) => warnings.push(format!("cost: {err}; no pricing and no spend cap")),
    }

    let notices = resumed_notice
        .into_iter()
        .chain(research_notice)
        .chain(implement_notice);
    startup::announce(&*startup_events, &loaded.errors, &warnings, notices);
    let mut turn_options = TurnOptions::new(ModelRole::Main);
    if let Some(model) = &config.model {
        turn_options = turn_options.with_override(model.clone());
    }
    Ok(App {
        service,
        session,
        turn_options,
        workspace: root,
        warnings,
        config_errors: loaded.errors.iter().map(startup::diagnostic).collect(),
        mcp,
        fs,
        file_search,
        shell: Arc::clone(&shell),
        shell_context: Arc::default(),
        agents,
        content_search,
        plugins,
        keymaps: loaded.keymaps,
        commands: loaded.commands,
        options: loaded.options,
        themes,
        mcp_specs: loaded.mcp_servers,
        mcp_trust_path,
        mcp_config,
        plugin_capabilities: loaded.plugin_capabilities,
        plugin_grants: Arc::new(Mutex::new(granted)),
        plugin_trust_path: plugin_trust.store,
        plugin_tools: loaded.tools,
        hooks: loaded.hooks,
        config_sources,
        db_path,
        decider,
        default_provider,
        preferences_path,
        catalog: catalog_for_picker,
        models,
        events,
        timeline,
        prompt_history,
        store,
        docs,
        implement,
        flow_storage,
        research,
        simulator,
        compute,
        formats,
    })
}

/// The system prompt: role, workspace, platform, how to work, the
/// component tools and the statistics tools.
#[must_use]
pub fn system_prompt(root: &WorkspaceRoot) -> String {
    prompt_around(&format!(
        "Workspace root: {}. Tool paths are relative to it; you cannot leave it.",
        root.as_path().display()
    ))
}

/// The system prompt around `workspace`, the line that says where the chat works.
fn prompt_around(workspace: &str) -> String {
    format!(
        "You are crest, a coding agent. You help the user with the code in their workspace \
         using the tools below.\n\
         \n\
         # Environment\n\
         - {workspace}\n\
         - Platform: {os} ({arch}).\n\
         {windows}\
         \n\
         # How to work\n\
         - Locate before reading: `find_file` for names, `grep` for contents, `tree` or \
         `list_files` for structure. Read the relevant part with `read_file` before changing it.\n\
         - Make the smallest change that solves the task, with `edit_file` (an exact, unique \
         match). Use `write_file` only for new files or full rewrites.\n\
         - Changes and commands may need the user's approval. If one is denied, do not retry \
         it; ask or take another approach.\n\
         - Be concise. When you change something, end with a short explanation of what changed \
         and why.\n\
         \n\
         {COMPONENT_TOOLS_PROMPT}\n\
         \n\
         {FORMAT_TOOLS_PROMPT}\n\
         \n\
         {FORM_TOOL_PROMPT}\n\
         \n\
         {COMPUTE_TOOLS_PROMPT}",
        workspace = workspace,
        os = std::env::consts::OS,
        arch = std::env::consts::ARCH,
        windows = if cfg!(windows) { WINDOWS_NOTE } else { "" },
    )
}

/// What the model must know on Windows, where its Unix habits fail.
const WINDOWS_NOTE: &str = "- `run_command` starts programs directly, without a shell: \
     Unix tools (`ls`, `cat`, `sh`, `sed`) are usually missing and shell builtins \
     (`dir`, `echo`) are not programs. Prefer crest's file tools; run builtins and \
     pipelines with `powershell -NoProfile -Command \"...\"`.\n";

/// The name shown for a chat: the one it already has, or the first
/// non-empty prompt, trimmed to 60 characters.
fn session_title(existing: Option<&str>, prompts: &[String]) -> Option<String> {
    if let Some(title) = existing.map(str::trim).filter(|title| !title.is_empty()) {
        return Some(title.to_owned());
    }
    let line = prompts
        .iter()
        .map(|line| line.trim())
        .find(|line| !line.is_empty())?;
    const MAX: usize = 60;
    let mut title: String = line.chars().take(MAX).collect();
    if line.chars().nth(MAX).is_some() {
        title.push('…');
    }
    Some(title)
}

/// Wall clock in Unix epoch milliseconds.
#[must_use]
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_prompt_names_the_workspace_and_the_components() {
        let dir = std::env::temp_dir().join("ws");
        let root = WorkspaceRoot::new(&dir).unwrap();
        let prompt = system_prompt(&root);
        let line = format!("Workspace root: {}.", dir.display());
        assert!(prompt.contains(&line), "{prompt}");
        assert!(prompt.contains(std::env::consts::OS));
        assert_eq!(prompt.contains(WINDOWS_NOTE), cfg!(windows));
        assert!(prompt.contains(COMPONENT_TOOLS_PROMPT));
        assert!(prompt.contains(FORM_TOOL_PROMPT));
        assert!(prompt.contains(FORMAT_TOOLS_PROMPT));
        assert!(prompt.ends_with(COMPUTE_TOOLS_PROMPT));
    }

    #[test]
    fn a_session_takes_its_title_from_the_first_prompt() {
        assert_eq!(session_title(None, &[]), None);
        assert_eq!(
            session_title(Some("  "), &["  ".into(), "hola".into()]).as_deref(),
            Some("hola")
        );
        assert_eq!(
            session_title(Some("kept"), &["other".into()]).as_deref(),
            Some("kept")
        );
        let title = session_title(None, &["a".repeat(80)]).unwrap();
        assert_eq!(title.chars().count(), 61);
        assert!(title.ends_with('…'));
    }

    #[test]
    fn config_defaults_to_the_current_directory_and_ask() {
        use clap::Parser;
        let args = Args::parse_from(["crest"]);
        let config = Config::from_args(&args).unwrap();
        assert_eq!(config.workspace, std::env::current_dir().unwrap());
        assert_eq!(config.mode, PermissionMode::Ask);
        assert_eq!(config.model, None);
        assert!(config.trust_mcp.is_empty());
        assert!(config.trust_plugins.is_empty());
        assert!(config.resume, "the window resumes by default");
        assert!(config.session_id.is_none());
        let headless = Config::from_args(&Args::parse_from(["crest", "--headless", "x"])).unwrap();
        assert!(!headless.resume);
    }

    #[test]
    fn the_window_starts_in_a_new_chat_with_no_directory_unless_one_is_given() {
        use clap::Parser;
        let bare = Config::for_window(&Args::parse_from(["crest"]));
        assert!(bare.is_standalone());
        assert!(!bare.resume, "a new chat on every start");
        let project = Config::for_window(&Args::parse_from(["crest", "/p"]));
        assert_eq!(project.workspace, PathBuf::from("/p"));
        assert!(project.resume, "a project resumes its last chat");
        let flag = Config::for_window(&Args::parse_from(["crest", "--workspace", "/w", "--new"]));
        assert_eq!(flag.workspace, PathBuf::from("/w"));
        assert!(!flag.resume);
    }
}
