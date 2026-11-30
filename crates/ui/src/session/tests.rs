use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use application::tools::files::{FileToolPorts, register_file_tools};
use application_core::ports::events::EventSink;
use application_core::ports::form::FormPort;
use application_core::ports::plugin::PluginAction;
use application_core::tools::registry::ToolRegistry;
use application_core::usecases::approval::SharedPermissions;
use application_core::usecases::permissions::ProjectRules;
use application_core::usecases::run_turn::{AgentDeps, AgentService, TurnOptions, UserInput};
use application_testing::fs::{InMemoryFs, ScriptedShell, test_root};
use application_testing::llm::{ScriptedLlm, ScriptedResponse};
use application_testing::permissions::MemoryPermissionStore;
use application_testing::system::{RecordingSink, RecordingTelemetry};
use domain::block::{BlockId, BlockKind, ToolStatus};
use domain::conversation::ContentPart;
use domain::conversation::Session as Conversation;
use domain::model::{ModelPolicy, ModelRole};
use domain::permission::PermissionPolicy;

use futures::channel::oneshot;
use gpui::{Focusable as _, ParentElement as _, Styled as _, TestAppContext, VisualTestContext};
use serde_json::json;

use super::*;
use crate::approval::UiApproval;
use crate::commands::unknown_command_hint;
use crate::help::{HelpView, Section, help_modal_id};
use crate::input::ModelPopup;
use crate::input::attachments::ImageMode;
use crate::mcp::{McpTab, McpView};
use crate::permissions::PermissionsView;
use application_core::ports::mcp::{McpServerState, McpTool};
use application_core::ports::plugin::{
    ConfigOrigin, McpOAuthClient, McpServerSpec, McpSource, McpTransport,
};
use application_core::usecases::mcp_servers::{
    McpAction, McpDraft, McpListing, McpServerInfo, McpToolInfo,
};

/// A controller over the real `AgentService`, running each turn on its
/// own thread as the binary runs it on tokio.
struct AgentController {
    service: Arc<AgentService>,
    conversation: Arc<futures::lock::Mutex<Conversation>>,
    events: Arc<dyn EventSink>,
    /// Keys given to `login`, in order.
    logins: Arc<Mutex<Vec<String>>>,
    /// The MCP servers, as the manager would list them.
    mcp: Arc<Mutex<Vec<McpServerInfo>>>,
    /// What the manager asked (`act github test`, `save None files`...).
    mcp_calls: Arc<Mutex<Vec<String>>>,
    /// The change stream, handed to the first session that asks.
    mcp_changes: Arc<Mutex<Option<futures::channel::mpsc::UnboundedReceiver<()>>>>,
    /// The requests of the turns run, in order.
    requests: Arc<Mutex<Vec<TurnRequest>>>,
}

impl SessionController for AgentController {
    fn run_turn(&self, request: TurnRequest) -> BoxFuture<'static, TurnEnd> {
        let (tx, rx) = oneshot::channel();
        let service = Arc::clone(&self.service);
        let conversation = Arc::clone(&self.conversation);
        let events = Arc::clone(&self.events);
        self.requests.lock().unwrap().push(request.clone());
        std::thread::spawn(move || {
            let end = futures::executor::block_on(async move {
                events.emit(DomainEvent::BlockAdded {
                    block: prompt_block_for(&request.prompt, request.doc_title.as_deref()),
                });
                let role = request.role.unwrap_or(ModelRole::Main);
                let mut opts = TurnOptions::new(role).with_cancel(request.cancel);
                if let Some(model) = request.model_override {
                    opts = opts.with_override(model);
                }
                let mut conversation = conversation.lock().await;
                let input = UserInput::new(request.prompt, request.images);
                match service.run_turn(&mut conversation, input, opts).await {
                    Ok(outcome) => TurnEnd::Finished(outcome.stop_reason),
                    Err(err) => TurnEnd::Failed(err.to_string()),
                }
            });
            tx.send(end).ok();
        });
        rx.map(|end| end.unwrap_or(TurnEnd::Failed("turn lost".into())))
            .boxed()
    }

    /// Reads the agents' reports as the binary does: a turn with them as
    /// its message.
    fn wake(&self, cancel: CancelToken) -> BoxFuture<'static, TurnEnd> {
        self.run_turn(TurnRequest {
            prompt: "(agent reports)".into(),
            images: Vec::new(),
            model_override: None,
            role: None,
            cancel,
            context: Vec::new(),
            doc_title: None,
            skill: None,
        })
    }

    fn permission_mode(&self) -> PermissionMode {
        self.service
            .permissions()
            .lock()
            .map(|policy| policy.mode)
            .unwrap_or_default()
    }

    fn set_permission_mode(&self, mode: PermissionMode) {
        if let Ok(mut policy) = self.service.permissions().lock() {
            policy.mode = mode;
        }
    }

    fn models(&self) -> Vec<ModelChoice> {
        ModelPolicy::default()
            .aliases()
            .into_iter()
            .map(|(alias, model)| ModelChoice { alias, model })
            .collect()
    }

    fn permission_rules(&self) -> BoxFuture<'static, RuleListing> {
        let service = Arc::clone(&self.service);
        async move {
            application_core::usecases::permissions::load_rules(
                service.permissions(),
                service.project_rules(),
            )
            .await
        }
        .boxed()
    }

    fn remove_permission_rule(
        &self,
        rule: PermissionRule,
    ) -> BoxFuture<'static, Result<(), String>> {
        let service = Arc::clone(&self.service);
        async move {
            application_core::usecases::permissions::remove_rule(
                service.permissions(),
                service.project_rules(),
                &rule,
            )
            .await
            .map_err(|err| err.to_string())
        }
        .boxed()
    }

    fn promote_permission_rule(
        &self,
        rule: PermissionRule,
    ) -> BoxFuture<'static, Result<(), String>> {
        let service = Arc::clone(&self.service);
        async move {
            application_core::usecases::permissions::promote_rule(
                service.permissions(),
                service.project_rules(),
                &rule,
            )
            .await
            .map_err(|err| err.to_string())
        }
        .boxed()
    }

    /// Two OpenCode models, besides the aliases.
    fn catalog_models(&self) -> BoxFuture<'static, Result<Vec<ModelChoice>, String>> {
        let models = ["opencode-go:glm-5.3", "opencode-go:kimi-k3"]
            .map(|id| ModelChoice {
                alias: id.to_owned(),
                model: ModelId::new(id),
            })
            .to_vec();
        futures::future::ready(Ok(models)).boxed()
    }

    /// Records the pick, as saving it would.
    fn select_model(&self, model: ModelId) -> BoxFuture<'static, Result<String, String>> {
        self.logins.lock().unwrap().push(format!("model {model}"));
        futures::future::ready(Ok(format!("model `{model}` selected"))).boxed()
    }

    fn new_session(&self) -> BoxFuture<'static, ()> {
        let conversation = Arc::clone(&self.conversation);
        async move {
            *conversation.lock().await = Conversation::new("/ws", 0);
        }
        .boxed()
    }

    fn resume_pending(&self, cancel: CancelToken) -> BoxFuture<'static, TurnEnd> {
        let (tx, rx) = oneshot::channel();
        let service = Arc::clone(&self.service);
        let conversation = Arc::clone(&self.conversation);
        std::thread::spawn(move || {
            let end = futures::executor::block_on(async move {
                let opts = TurnOptions::new(ModelRole::Main).with_cancel(cancel);
                let mut conversation = conversation.lock().await;
                match service.resume_pending_tools(&mut conversation, opts).await {
                    Ok(Some(outcome)) => TurnEnd::Finished(outcome.stop_reason),
                    Ok(None) => TurnEnd::Finished(StopReason::EndTurn),
                    Err(err) => TurnEnd::Failed(err.to_string()),
                }
            });
            tx.send(end).ok();
        });
        rx.map(|end| end.unwrap_or(TurnEnd::Failed("turn lost".into())))
            .boxed()
    }

    /// Adds the images as blocks, as the binary does.
    fn post_images(
        &self,
        caption: String,
        images: Vec<ImageAttachment>,
    ) -> BoxFuture<'static, Reply> {
        for block in application_core::usecases::user_blocks::user_blocks(&caption, &images) {
            self.events.emit(DomainEvent::BlockAdded { block });
        }
        futures::future::ready(Reply::Done).boxed()
    }

    /// Callback 7 is `function() app.cmd("clear") end`.
    fn run_callback(&self, id: u64, _args: serde_json::Value) -> BoxFuture<'static, Reply> {
        let reply = match id {
            7 => Reply::Actions(vec![PluginAction::Cmd {
                command: "clear".into(),
            }]),
            _ => Reply::Notice(NoticeLevel::Error, format!("callback {id}?")),
        };
        futures::future::ready(reply).boxed()
    }

    /// Only `sk-ant-good` is accepted; `sk-ant-slow` never answers.
    fn login(&self, _account: Account, key: String) -> BoxFuture<'static, Result<String, String>> {
        self.logins.lock().unwrap().push(key.clone());
        if key == "sk-ant-slow" {
            return futures::future::pending().boxed();
        }
        let result = if key == "sk-ant-good" {
            Ok("stored".to_owned())
        } else {
            Err("Anthropic rejected this key".to_owned())
        };
        futures::future::ready(result).boxed()
    }

    fn logout(&self, _account: Option<Account>) -> BoxFuture<'static, Result<String, String>> {
        futures::future::ready(Ok("deleted".to_owned())).boxed()
    }

    /// `/review` sends a prompt with the plan role; `/loop` calls itself;
    /// `/slow` answers after 2 s, like a flow running to its gate.
    fn run_command(&self, command: Command) -> Option<BoxFuture<'static, Reply>> {
        let reply = match command {
            Command::Shell(args) => Reply::Notice(NoticeLevel::Info, format!("ran [{args}]")),
            Command::Other { name, .. } if name == "slow" => {
                let (tx, rx) = oneshot::channel();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(2));
                    tx.send(Reply::Notice(NoticeLevel::Info, "slow done".into()))
                        .ok();
                });
                return Some(rx.map(|reply| reply.unwrap_or(Reply::Done)).boxed());
            }
            Command::Other { name, arg } if name == "review" => {
                Reply::Actions(vec![PluginAction::Send {
                    text: format!("revisa {arg}"),
                    role: Some(ModelRole::Plan),
                }])
            }
            Command::Other { name, .. } if name == "loop" => {
                Reply::Actions(vec![PluginAction::Cmd {
                    command: "loop".into(),
                }])
            }
            _ => return None,
        };
        Some(futures::future::ready(reply).boxed())
    }

    fn mcp_servers(&self) -> BoxFuture<'static, McpListing> {
        let servers = self.mcp.lock().unwrap().clone();
        futures::future::ready(McpListing {
            servers,
            can_edit: true,
            global_file: Some("/home/u/.config/crest/mcp.json".into()),
            workspace_file: Some("/ws/.crest/mcp.json".into()),
        })
        .boxed()
    }

    /// Changes the fixture as the real manager would; `login` never
    /// answers (the browser), `cancel-login` does.
    fn mcp_act(
        &self,
        name: String,
        action: McpAction,
    ) -> BoxFuture<'static, Result<String, String>> {
        self.mcp_calls
            .lock()
            .unwrap()
            .push(format!("act {name} {}", action.as_str()));
        let mut servers = self.mcp.lock().unwrap();
        let Some(server) = servers.iter_mut().find(|s| s.spec.name == name) else {
            return futures::future::ready(Err(format!("no MCP server `{name}`"))).boxed();
        };
        let said = match action {
            McpAction::Disable => {
                server.state = McpServerState::Disabled;
                format!("MCP server `{name}` disabled")
            }
            McpAction::Enable | McpAction::Restart | McpAction::Trust => {
                server.state = McpServerState::Ready {
                    tool_count: server.tools.len(),
                };
                format!("MCP server `{name}` restarting")
            }
            McpAction::Test => "connected in 12 ms · 2 tools".to_owned(),
            McpAction::Login => return futures::future::pending().boxed(),
            McpAction::CancelLogin => "login cancelled".to_owned(),
            McpAction::Logout => {
                server.logged_in = Some(false);
                format!("MCP server `{name}`: login tokens deleted")
            }
        };
        futures::future::ready(Ok(said)).boxed()
    }

    fn mcp_save(
        &self,
        previous: Option<String>,
        draft: McpDraft,
    ) -> BoxFuture<'static, Result<String, String>> {
        self.mcp_calls
            .lock()
            .unwrap()
            .push(format!("save {previous:?} {}", draft.name));
        let mut servers = self.mcp.lock().unwrap();
        let taken: Vec<String> = servers
            .iter()
            .map(|s| s.spec.name.clone())
            .filter(|n| previous.as_deref() != Some(n.as_str()))
            .collect();
        let spec = match draft.validate(&taken) {
            Ok(spec) => spec,
            Err(problem) => return futures::future::ready(Err(problem)).boxed(),
        };
        let name = spec.name.clone();
        let info = McpServerInfo::new(spec, McpServerState::Starting);
        match previous.and_then(|p| servers.iter().position(|s| s.spec.name == p)) {
            Some(at) => servers[at] = info,
            None => servers.push(info),
        }
        futures::future::ready(Ok(format!("MCP server `{name}` saved; starting"))).boxed()
    }

    fn mcp_remove(&self, name: String) -> BoxFuture<'static, Result<String, String>> {
        self.mcp_calls
            .lock()
            .unwrap()
            .push(format!("remove {name}"));
        self.mcp.lock().unwrap().retain(|s| s.spec.name != name);
        futures::future::ready(Ok(format!("MCP server `{name}` removed"))).boxed()
    }

    fn mcp_test(&self, draft: McpDraft) -> BoxFuture<'static, Result<String, String>> {
        self.mcp_calls
            .lock()
            .unwrap()
            .push(format!("test-spec {}", draft.name));
        futures::future::ready(Ok("connected in 3 ms · 2 tools".to_owned())).boxed()
    }

    fn mcp_changes(&self) -> futures::stream::BoxStream<'static, ()> {
        match self.mcp_changes.lock().unwrap().take() {
            Some(rx) => rx.boxed(),
            None => futures::stream::pending().boxed(),
        }
    }
}

/// The MCP servers of the harness: two of every kind the manager shows.
fn mcp_fixture() -> Vec<McpServerInfo> {
    let stdio = |command: &str| McpTransport::Stdio {
        command: command.into(),
        args: vec!["-y".into()],
        env: std::collections::BTreeMap::from([("API_KEY".to_owned(), "secret".to_owned())]),
        cwd: None,
    };
    let http = |url: &str| McpTransport::Http {
        url: url.into(),
        headers: std::collections::BTreeMap::new(),
        oauth: Some(McpOAuthClient::default()),
    };
    let spec = |name: &str, transport, origin, source| {
        let mut spec = McpServerSpec::new(name, transport);
        spec.origin = origin;
        spec.source = source;
        spec
    };
    let tool = |name: &str| {
        McpToolInfo::from(&McpTool {
            server: "github".into(),
            name: name.into(),
            description: format!("{name} something"),
            input_schema: json!({
                "type": "object",
                "properties": { "owner": { "type": "string", "description": "the owner" } },
                "required": ["owner"]
            }),
        })
    };
    let mut github = McpServerInfo::new(
        spec(
            "github",
            http("https://api.githubcopilot.com/mcp/"),
            ConfigOrigin::Global,
            McpSource::Json,
        ),
        McpServerState::Ready { tool_count: 2 },
    );
    github.tools = vec![tool("list_issues"), tool("create_issue")];
    github.logged_in = Some(true);
    let filesystem = McpServerInfo::new(
        spec(
            "filesystem",
            stdio("npx"),
            ConfigOrigin::Global,
            McpSource::Lua,
        ),
        McpServerState::Ready { tool_count: 0 },
    );
    let linear = McpServerInfo::new(
        spec(
            "linear",
            http("https://mcp.linear.app/mcp"),
            ConfigOrigin::Global,
            McpSource::Json,
        ),
        McpServerState::NeedsLogin {
            message: "the server answered 401".into(),
        },
    );
    let mut postgres = McpServerInfo::new(
        spec(
            "postgres",
            stdio("uvx"),
            ConfigOrigin::Workspace,
            McpSource::Json,
        ),
        McpServerState::Failed {
            message: "exited during startup".into(),
        },
    );
    postgres.stderr = vec!["connection refused".into()];
    let repo = McpServerInfo::new(
        spec(
            "repo-tools",
            stdio("./tools/mcp"),
            ConfigOrigin::Workspace,
            McpSource::Lua,
        ),
        McpServerState::Untrusted,
    );
    let browser = McpServerInfo::new(
        spec(
            "browser",
            stdio("npx"),
            ConfigOrigin::Global,
            McpSource::Json,
        ),
        McpServerState::Disabled,
    );
    vec![github, filesystem, linear, postgres, repo, browser]
}

struct Harness {
    session: Entity<Session>,
    /// The agent's policy.
    permissions: SharedPermissions,
    /// Holds the project's `permissions.local.toml` (workspace `/ws`).
    rules_file: Arc<MemoryPermissionStore>,
    llm: Arc<ScriptedLlm>,
    sink: Arc<RecordingSink>,
    logins: Arc<Mutex<Vec<String>>>,
    reopens: Rc<RefCell<Vec<SessionEvent>>>,
    /// The MCP servers the controller lists.
    mcp: Arc<Mutex<Vec<McpServerInfo>>>,
    /// What the manager asked of the controller.
    mcp_calls: Arc<Mutex<Vec<String>>>,
    /// Tells the session the MCP servers changed.
    mcp_tx: futures::channel::mpsc::UnboundedSender<()>,
    /// The requests of the turns the agent ran.
    requests: Arc<Mutex<Vec<TurnRequest>>>,
}

/// Hosts the root view as the window's root.
struct Host(Entity<RootView>);

impl Render for Host {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone())
    }
}

fn harness(
    script: Vec<ScriptedResponse>,
    cx: &mut TestAppContext,
) -> (Harness, &mut VisualTestContext) {
    harness_with(script, Vec::new(), cx)
}

fn harness_with(
    script: Vec<ScriptedResponse>,
    history: Vec<Block>,
    cx: &mut TestAppContext,
) -> (Harness, &mut VisualTestContext) {
    harness_full(script, history, |_, _| {}, cx)
}

/// A harness whose agent also has the tools `register` adds; the
/// `FormPort` given answers in the session's form blocks.
fn harness_full(
    script: Vec<ScriptedResponse>,
    history: Vec<Block>,
    register: impl FnOnce(&mut ToolRegistry, Arc<dyn FormPort>),
    cx: &mut TestAppContext,
) -> (Harness, &mut VisualTestContext) {
    harness_resuming(script, Conversation::new("/ws", 0), history, register, cx)
}

/// [`harness_full`] over a saved `conversation`; a turn it leaves
/// pending is resumed as the session opens.
fn harness_resuming(
    script: Vec<ScriptedResponse>,
    conversation: Conversation,
    history: Vec<Block>,
    register: impl FnOnce(&mut ToolRegistry, Arc<dyn FormPort>),
    cx: &mut TestAppContext,
) -> (Harness, &mut VisualTestContext) {
    harness_parts(script, conversation, history, register, |_| {}, cx)
}

/// A harness whose session runs `keymap` (no `<leader>x` callback).
fn harness_keymap(
    keymap: Keymap<Action>,
    cx: &mut TestAppContext,
) -> (Harness, &mut VisualTestContext) {
    harness_parts(
        Vec::new(),
        Conversation::new("/ws", 0),
        Vec::new(),
        |_, _| {},
        move |parts| parts.keymap = keymap,
        cx,
    )
}

/// [`harness_resuming`], with `tweak` changing the parts last.
fn harness_parts(
    script: Vec<ScriptedResponse>,
    conversation: Conversation,
    history: Vec<Block>,
    register: impl FnOnce(&mut ToolRegistry, Arc<dyn FormPort>),
    tweak: impl FnOnce(&mut SessionParts),
    cx: &mut TestAppContext,
) -> (Harness, &mut VisualTestContext) {
    cx.executor().allow_parking();
    cx.update(gpui_component::init);
    let fs = Arc::new(InMemoryFs::new(test_root()).with_file("src/lib.rs", "pub fn add() {}\n"));
    let (sink, events) = RecordingSink::with_channel();
    let sink = Arc::new(sink);
    let (approval, approvals) = UiApproval::channel();
    let (form, forms) = crate::form::UiForm::channel();
    let llm = Arc::new(ScriptedLlm::new(script));
    let mut tools = ToolRegistry::new();
    register(&mut tools, Arc::new(form));
    register_file_tools(
        &mut tools,
        FileToolPorts {
            file_search: fs.clone(),
            content_search: fs.clone(),
            fs: fs.clone(),
            shell: Arc::new(ScriptedShell::new()),
            rewriter: None,
        },
    )
    .unwrap();
    let service = AgentService::new(
        AgentDeps {
            llm: llm.clone(),
            events: sink.clone(),
            approval: Arc::new(approval),
            telemetry: Arc::new(RecordingTelemetry::new()),
        },
        tools,
        ModelPolicy::default(),
        Arc::new(Mutex::new(PermissionPolicy::new(PermissionMode::Ask))),
    );
    let rules_file = Arc::new(MemoryPermissionStore::new());
    let service = service.with_project_rules(ProjectRules::new(rules_file.clone(), "/ws"));
    let permissions = Arc::clone(service.permissions());
    let logins = Arc::new(Mutex::new(Vec::new()));
    let resume_pending = !conversation.pending_tool_uses().is_empty();
    let mcp = Arc::new(Mutex::new(mcp_fixture()));
    let requests = Arc::new(Mutex::new(Vec::new()));
    let mcp_calls = Arc::new(Mutex::new(Vec::new()));
    let (mcp_tx, mcp_rx) = futures::channel::mpsc::unbounded();
    let controller = Arc::new(AgentController {
        service: Arc::new(service),
        conversation: Arc::new(futures::lock::Mutex::new(conversation)),
        events: sink.clone(),
        logins: Arc::clone(&logins),
        mcp: Arc::clone(&mcp),
        mcp_calls: Arc::clone(&mcp_calls),
        mcp_changes: Arc::new(Mutex::new(Some(mcp_rx))),
        requests: Arc::clone(&requests),
    });
    let mut parts = SessionParts::new(controller, events, approvals, fs.clone(), fs.clone());
    parts.fs = Some(fs);
    parts.forms = Some(forms);
    parts.resume_pending = resume_pending;
    parts.keymap.set("<leader>x", Action::Callback(7)).unwrap();
    parts.history = history;
    tweak(&mut parts);
    let slot = Rc::new(RefCell::new(None));
    let out = slot.clone();
    let (_host, cx) = cx.add_window_view(move |window, cx| {
        let (root, session) = open(parts, window, cx);
        *out.borrow_mut() = Some(session);
        Host(root)
    });
    cx.run_until_parked();
    let session = slot.borrow_mut().take().unwrap();
    let reopens = Rc::new(RefCell::new(Vec::new()));
    let seen = reopens.clone();
    cx.update(|_, cx| {
        cx.subscribe(&session, move |_, event: &SessionEvent, _| {
            seen.borrow_mut().push(event.clone());
        })
        .detach();
    });
    (
        Harness {
            session,
            permissions,
            rules_file,
            llm,
            sink,
            logins,
            reopens,
            mcp,
            mcp_calls,
            mcp_tx,
            requests,
        },
        cx,
    )
}

/// Runs the UI until `done` holds; the agent runs on other threads.
fn wait_until(
    h: &Harness,
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&Session, &App) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if h.session.read_with(cx, |s, cx| done(s, cx)) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn blocks(h: &Harness, cx: &mut VisualTestContext) -> Vec<BlockKind> {
    h.session.read_with(cx, |s, cx| {
        s.timeline()
            .read(cx)
            .state()
            .entries()
            .iter()
            .map(|e| e.block.kind.clone())
            .collect()
    })
}

fn text_of(kind: &BlockKind) -> Option<&str> {
    match kind {
        BlockKind::Text { markdown } => Some(markdown),
        _ => None,
    }
}

fn send(text: &str, cx: &mut VisualTestContext) {
    cx.simulate_input(text);
    cx.simulate_keystrokes("enter");
}

fn finished(h: &Harness) -> Vec<StopReason> {
    h.sink
        .events()
        .into_iter()
        .filter_map(|event| match event {
            DomainEvent::TurnFinished { stop_reason, .. } => Some(stop_reason),
            _ => None,
        })
        .collect()
}

fn login_view(h: &Harness, cx: &mut VisualTestContext) -> Entity<LoginView> {
    h.session.read_with(cx, |s, _| s.login_view().clone())
}

fn submit_key(h: &Harness, key: &str, cx: &mut VisualTestContext) {
    let login = login_view(h, cx);
    cx.update(|window, cx| {
        login.update(cx, |login, cx| {
            login.set_key(key, window, cx);
            login.submit(cx);
        });
    });
}

#[gpui::test]
fn login_checks_the_key_out_of_the_prompt_and_reopens(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    send("/login", cx);
    cx.run_until_parked();
    let login = login_view(&h, cx);
    assert!(login.read_with(cx, |l, _| l.is_open()));

    submit_key(&h, "sk-ant-bad", cx);
    wait_until(&h, cx, "the rejection", |s, cx| {
        s.login_view().read(cx).error().is_some()
    });
    assert!(
        login.read_with(cx, |l, _| l.is_open()),
        "an error keeps it open"
    );
    assert!(h.reopens.borrow().is_empty());

    submit_key(&h, "sk-ant-good", cx);
    wait_until(&h, cx, "the dialog to close", |s, cx| {
        !s.login_view().read(cx).is_open()
    });
    assert_eq!(*h.logins.lock().unwrap(), ["sk-ant-bad", "sk-ant-good"]);
    assert_eq!(
        *h.reopens.borrow(),
        [SessionEvent::Reopen {
            notice: Some((NoticeLevel::Info, "stored".into()))
        }]
    );
    let history = h
        .session
        .read_with(cx, |s, cx| s.input().read(cx).history().to_vec());
    assert!(
        history.iter().all(|line| !line.contains("sk-ant")),
        "{history:?}"
    );
    assert!(h.llm.requests().is_empty(), "no turn ran");
}

#[gpui::test]
fn login_names_the_account_and_tab_switches_it(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    send("/login opencode", cx);
    cx.run_until_parked();
    let login = login_view(&h, cx);
    assert_eq!(
        login.read_with(cx, |l, _| (l.is_open(), l.account())),
        (true, Account::OpenCode)
    );
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    assert_eq!(login.read_with(cx, |l, _| l.account()), Account::Anthropic);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();

    send("/login openai", cx);
    cx.run_until_parked();
    assert!(!login.read_with(cx, |l, _| l.is_open()), "unknown account");
}

#[gpui::test]
fn a_login_check_can_be_cancelled_and_times_out(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    send("/login", cx);
    cx.run_until_parked();
    let login = login_view(&h, cx);
    login.update_in(cx, |l, window, cx| {
        l.set_key("sk-ant-slow", window, cx);
        l.submit(cx);
    });
    cx.run_until_parked();
    assert!(login.read_with(cx, |l, _| l.is_busy()));
    cx.simulate_keystrokes("escape");
    assert!(
        !login.read_with(cx, |l, _| l.is_open()),
        "Esc cancels the check"
    );
    h.session.read_with(cx, |s, _| {
        assert!(s.login_check.is_none(), "the check is dropped")
    });
    cx.update(|window, cx| {
        let input = h.session.read(cx).input().focus_handle(cx);
        assert!(input.contains_focused(window, cx), "back in the prompt");
    });

    // The Cancel button works as well, and an unanswered check times out.
    send("/login", cx);
    cx.run_until_parked();
    login.update_in(cx, |l, window, cx| {
        l.set_key("sk-ant-slow", window, cx);
        l.submit(cx);
    });
    cx.run_until_parked();
    cx.executor().advance_clock(LOGIN_TIMEOUT);
    cx.run_until_parked();
    login.read_with(cx, |l, _| {
        assert!(l.is_open() && !l.is_busy());
        assert!(l.error().is_some_and(|e| e.contains("did not answer")));
    });
    let cancel = cx.debug_bounds("login-cancel").expect("Cancel drawn");
    cx.simulate_click(cancel.center(), gpui::Modifiers::none());
    assert!(!login.read_with(cx, |l, _| l.is_open()), "Cancel closes it");
}

#[gpui::test]
fn login_tabs_switch_the_account_on_click(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    send("/login", cx);
    cx.run_until_parked();
    let login = login_view(&h, cx);
    assert_eq!(login.read_with(cx, |l, _| l.account()), Account::Anthropic);

    let tab = cx
        .debug_bounds("login-tab-opencode")
        .expect("OpenCode tab drawn");
    cx.simulate_click(tab.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert_eq!(login.read_with(cx, |l, _| l.account()), Account::OpenCode);

    cx.simulate_input("oc-typed");
    cx.run_until_parked();
    login.update(cx, |l, cx| l.submit(cx));
    cx.run_until_parked();
    assert_eq!(
        *h.logins.lock().unwrap(),
        ["oc-typed"],
        "the field kept the focus"
    );
}

#[gpui::test]
fn the_login_card_saves_with_its_button_and_closes_with_its_cross(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    send("/login", cx);
    cx.run_until_parked();
    let login = login_view(&h, cx);
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    // The card is the tour's: as wide, and inside the window.
    let card = cx.debug_bounds("login-card").expect("the card is drawn");
    assert_eq!(f32::from(card.size.width), 440.);
    for part in ["login-tab-anthropic", "login-tab-opencode", "login-cancel"] {
        let bounds = cx.debug_bounds(part).unwrap_or_else(|| panic!("{part}"));
        assert!(card.contains(&bounds.center()), "{part} is on the card");
    }

    // Save key with an empty field asks for the key and checks nothing.
    let save = cx.debug_bounds("login-save").expect("Save key drawn");
    cx.simulate_click(save.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    login.read_with(cx, |l, _| {
        assert!(l.is_open() && !l.is_busy());
        assert!(l.error().is_some(), "an empty key is asked for");
    });
    assert!(h.logins.lock().unwrap().is_empty());

    // With a key it submits, as Enter does.
    login.update_in(cx, |l, window, cx| l.set_key("sk-ant-good", window, cx));
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let save = cx.debug_bounds("login-save").expect("Save key drawn");
    cx.simulate_click(save.center(), gpui::Modifiers::none());
    wait_until(&h, cx, "the dialog to close", |s, cx| {
        !s.login_view().read(cx).is_open()
    });
    assert_eq!(*h.logins.lock().unwrap(), ["sk-ant-good"]);

    // The cross closes it without a key.
    send("/login", cx);
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let close = cx.debug_bounds("login-close").expect("the cross is drawn");
    cx.simulate_click(close.center(), gpui::Modifiers::none());
    assert!(
        !login.read_with(cx, |l, _| l.is_open()),
        "the cross closes it"
    );
    assert_eq!(h.logins.lock().unwrap().len(), 1);
}

#[gpui::test]
fn logout_reopens_and_esc_closes_the_dialog(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    send("/logout", cx);
    cx.run_until_parked();
    assert_eq!(
        *h.reopens.borrow(),
        [SessionEvent::Reopen {
            notice: Some((NoticeLevel::Info, "deleted".into()))
        }]
    );
    let login = login_view(&h, cx);
    assert!(!login.read_with(cx, |l, _| l.is_open()));
    cx.update(|window, cx| {
        login.update(cx, |login, cx| login.show(Account::Anthropic, window, cx));
    });
    cx.run_until_parked();
    cx.simulate_input("sk-ant-typed");
    cx.run_until_parked();
    let prompt = h.session.read_with(cx, |s, cx| s.input().read(cx).text(cx));
    assert!(
        !prompt.contains("sk-ant"),
        "the key reached the prompt: {prompt}"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!login.read_with(cx, |l, _| l.is_open()), "Esc closes it");
}

#[gpui::test]
fn a_prompt_runs_a_full_turn_with_streaming_and_a_tool(cx: &mut TestAppContext) {
    let script = vec![
        ScriptedResponse::text("Busco la función.").then_tool_use(
            "toolu_1",
            "find_file",
            json!({ "query": "lib" }),
        ),
        ScriptedResponse::text("Está en src/lib.rs."),
    ];
    let (h, cx) = harness(script, cx);
    send("dónde está add", cx);
    wait_until(&h, cx, "the turn to end", |s, _| !s.is_running());

    let kinds = blocks(&h, cx);
    let texts: Vec<_> = kinds.iter().filter_map(text_of).collect();
    assert_eq!(
        texts,
        [
            "> dónde está add\n",
            "Busco la función.",
            "Está en src/lib.rs."
        ]
    );
    assert!(
        kinds.iter().any(|kind| matches!(
            kind,
            BlockKind::ToolCall { name, status: ToolStatus::Succeeded, .. } if name == "find_file"
        )),
        "{kinds:?}"
    );
    let deltas = h
        .sink
        .events()
        .iter()
        .filter(|e| matches!(e, DomainEvent::TextDelta { .. }))
        .count();
    assert!(deltas >= 2, "the text arrived as deltas");
    assert_eq!(finished(&h), [StopReason::EndTurn]);
    assert_eq!(h.llm.remaining(), 0);
    h.session.read_with(cx, |s, cx| {
        assert!(!s.status().read(cx).state().is_busy());
    });
}

#[gpui::test]
fn ctrl_c_interrupts_the_turn_and_the_input_accepts_the_next(cx: &mut TestAppContext) {
    let script = vec![ScriptedResponse::text("hola mundo cruel").hang_after(4)];
    let (h, cx) = harness(script, cx);
    send("saluda", cx);
    wait_until(&h, cx, "the partial answer", |s, cx| {
        s.timeline()
            .read(cx)
            .state()
            .entries()
            .iter()
            .filter_map(|e| text_of(&e.block.kind))
            .any(|text| text.starts_with("hola"))
    });
    h.session
        .read_with(cx, |s, _| assert!(s.is_running(), "the model hangs"));

    cx.simulate_input("borrador");
    cx.simulate_keystrokes("ctrl-c");
    cx.run_until_parked();
    h.session.read_with(cx, |s, cx| {
        assert_eq!(
            s.input().read(cx).text(cx),
            "",
            "the first clears the prompt"
        );
        assert!(s.is_running(), "and leaves the turn alone");
    });

    cx.simulate_keystrokes("ctrl-c");
    wait_until(&h, cx, "the interrupted turn", |s, _| !s.is_running());
    assert_eq!(finished(&h), [StopReason::Interrupted]);

    h.llm.push(ScriptedResponse::text("de nuevo"));
    send("otra vez", cx);
    wait_until(&h, cx, "the second turn", |s, _| !s.is_running());
    assert_eq!(finished(&h), [StopReason::Interrupted, StopReason::EndTurn]);
    let kinds = blocks(&h, cx);
    assert_eq!(
        kinds.iter().filter_map(text_of).next_back(),
        Some("de nuevo")
    );
}

#[gpui::test]
fn a_running_command_keeps_the_session_busy_and_queues_prompts(cx: &mut TestAppContext) {
    let (h, cx) = harness(vec![ScriptedResponse::text("hecho")], cx);
    cx.simulate_input("/slow");
    cx.simulate_keystrokes("enter");
    h.session.read_with(cx, |s, cx| {
        assert!(s.is_busy() && !s.is_running());
        assert!(s.activity().read(cx).state().is_working());
    });
    send("mientras", cx);
    h.session.read_with(cx, |s, cx| {
        assert_eq!(s.queued(), 1);
        assert_eq!(s.activity().read(cx).state().queue(), ["mientras"]);
    });
    assert_eq!(h.llm.remaining(), 1, "nothing was sent yet");

    // Up in the empty prompt takes it back; Enter queues it again.
    cx.simulate_keystrokes("up");
    h.session.read_with(cx, |s, cx| {
        assert_eq!(s.queued(), 0);
        assert_eq!(s.input().read(cx).text(cx), "mientras");
    });
    cx.simulate_input(" tanto");
    cx.simulate_keystrokes("enter");
    h.session.read_with(cx, |s, _| assert_eq!(s.queued(), 1));

    wait_until(&h, cx, "the command and the queued turn", |s, _| {
        !s.is_busy() && s.queued() == 0
    });
    assert_eq!(h.llm.remaining(), 0, "the queued prompt was sent");
    let kinds = blocks(&h, cx);
    assert!(
        kinds
            .iter()
            .filter_map(text_of)
            .any(|text| text == "> mientras tanto\n"),
        "{kinds:?}"
    );
    h.session.read_with(cx, |s, cx| {
        let activity = s.activity().read(cx).state();
        assert!(!activity.is_working() && activity.queue().is_empty());
    });
}

#[gpui::test]
fn a_prompt_sent_while_a_form_waits_answers_it_in_prose(cx: &mut TestAppContext) {
    use application_core::tools::form::AskUserTool;
    use domain::form::FormState;

    let script = vec![
        ScriptedResponse::tool_use(
            "toolu_1",
            "ask_user",
            json!({"title": "Which?", "schema": {"properties": {
                "lang": {"type": "string", "enum": ["rust", "lua"]}}}}),
        ),
        ScriptedResponse::text("vale"),
    ];
    let register = |tools: &mut ToolRegistry, port: Arc<dyn FormPort>| {
        tools.register_typed(AskUserTool::new(port)).unwrap();
    };
    let (h, cx) = harness_full(script, Vec::new(), register, cx);
    send("hola", cx);
    wait_until(&h, cx, "the form", |s, cx| s.waiting_form(cx).is_some());
    h.session.read_with(cx, |s, _| assert!(s.is_running()));

    // Back to the prompt, and the answer is typed there.
    h.session
        .update_in(cx, |s, window, cx| s.focus_input(window, cx));
    send("mejor en python", cx);
    wait_until(&h, cx, "the turn", |s, _| !s.is_running());
    h.session.read_with(cx, |s, _| assert_eq!(s.queued(), 0));
    assert_eq!(
        h.llm.remaining(),
        0,
        "the tool returned and the model answered"
    );
    let replied: Vec<Option<String>> = h
        .sink
        .events()
        .into_iter()
        .filter_map(|event| match event {
            DomainEvent::BlockUpdated { block } => match block.kind {
                BlockKind::Form(spec) if spec.state == FormState::Replied => Some(spec.reply),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(replied, [Some("mejor en python".to_owned())]);
    let kinds = blocks(&h, cx);
    assert_eq!(
        kinds.iter().filter_map(text_of).next_back(),
        Some("vale"),
        "{kinds:?}"
    );
}

#[gpui::test]
fn a_form_left_waiting_by_a_restart_is_asked_again_on_open(cx: &mut TestAppContext) {
    use application_core::tools::form::AskUserTool;
    use domain::block::BlockId;
    use domain::conversation::{Message, Role, ToolUseId, Turn};
    use domain::form::{FormSpec, FormState};

    // The saved session: a turn cut while `ask_user` waited, and the
    // blocks the timeline showed then.
    let input = json!({"title": "Which?", "schema": {"properties": {
        "lang": {"type": "string", "enum": ["rust", "lua"]}}}});
    let mut conversation = Conversation::new("/ws", 0);
    let mut turn = Turn::new(Message::user_text("hola"));
    turn.messages.push(Message::new(
        Role::Assistant,
        vec![ContentPart::ToolUse {
            id: ToolUseId::new("toolu_1"),
            name: "ask_user".into(),
            input: input.clone(),
        }],
    ));
    conversation.push_turn(turn, 1);
    let spec: FormSpec = serde_json::from_value(json!({
        "title": "Which?",
        "fields": [{"name": "lang", "type": "enum",
                    "options": [{"value": "rust"}, {"value": "lua"}]}]
    }))
    .unwrap();
    let history = vec![
        prompt_block("hola"),
        Block {
            id: BlockId::for_tool_use("toolu_1", "tool_call"),
            kind: BlockKind::ToolCall {
                tool_use_id: "toolu_1".into(),
                name: "ask_user".into(),
                summary: "Which?".into(),
                input,
                status: ToolStatus::Running,
                output: None,
            },
        },
        Block {
            id: BlockId::for_tool_use("toolu_1", "form"),
            kind: BlockKind::Form(spec),
        },
    ];
    let register = |tools: &mut ToolRegistry, port: Arc<dyn FormPort>| {
        tools.register_typed(AskUserTool::new(port)).unwrap();
    };
    let (h, cx) = harness_resuming(
        vec![ScriptedResponse::text("vale")],
        conversation,
        history,
        register,
        cx,
    );

    // Opened: the turn resumes and the form waits again, in its block.
    wait_until(&h, cx, "the form", |s, cx| s.waiting_form(cx).is_some());
    h.session.read_with(cx, |s, _| assert!(s.is_running()));
    let forms = blocks(&h, cx)
        .iter()
        .filter(|kind| matches!(kind, BlockKind::Form(_)))
        .count();
    assert_eq!(forms, 1, "the same block, not a second form");

    // Answered in the chat: the model goes on.
    h.session
        .update_in(cx, |s, window, cx| s.focus_input(window, cx));
    send("rust", cx);
    wait_until(&h, cx, "the turn", |s, _| !s.is_running());
    let kinds = blocks(&h, cx);
    assert!(
        kinds.iter().any(|kind| matches!(
            kind,
            BlockKind::Form(spec) if spec.state == FormState::Replied
        )),
        "{kinds:?}"
    );
    assert_eq!(
        kinds.iter().filter_map(text_of).next_back(),
        Some("vale"),
        "{kinds:?}"
    );
    assert_eq!(finished(&h), [StopReason::EndTurn]);
}

#[gpui::test]
fn prompts_sent_during_a_turn_are_queued(cx: &mut TestAppContext) {
    let script = vec![
        ScriptedResponse::text("uno").hang_after(2),
        ScriptedResponse::text("dos"),
    ];
    let (h, cx) = harness(script, cx);
    send("primero", cx);
    // The turn runs on another thread: wait until it has taken its
    // answer, or Ctrl+C could land before the model is ever called.
    let llm = h.llm.clone();
    wait_until(&h, cx, "the first turn to reach the model", move |_, _| {
        llm.remaining() == 1
    });
    send("segundo", cx);
    h.session.read_with(cx, |s, _| assert_eq!(s.queued(), 1));
    // Ctrl+C drops the queue with the turn.
    cx.simulate_keystrokes("ctrl-c");
    wait_until(&h, cx, "the interrupted turn", |s, _| !s.is_running());
    h.session.read_with(cx, |s, _| assert_eq!(s.queued(), 0));
    assert_eq!(h.llm.remaining(), 1, "the queued prompt was not sent");
}

#[gpui::test]
fn leader_u_takes_the_queued_prompt_back_and_leader_ctrl_c_interrupts(cx: &mut TestAppContext) {
    let script = vec![
        ScriptedResponse::text("uno").hang_after(2),
        ScriptedResponse::text("dos"),
    ];
    let (h, cx) = harness(script, cx);
    send("primero", cx);
    let llm = h.llm.clone();
    wait_until(&h, cx, "the first turn to reach the model", move |_, _| {
        llm.remaining() == 1
    });
    send("segundo", cx);
    h.session.read_with(cx, |s, _| assert_eq!(s.queued(), 1));
    cx.simulate_keystrokes("ctrl-g u");
    h.session.read_with(cx, |s, cx| {
        assert_eq!(s.queued(), 0);
        assert_eq!(s.input().read(cx).text(cx), "segundo");
    });
    cx.simulate_keystrokes("ctrl-g ctrl-c");
    wait_until(&h, cx, "the interrupted turn", |s, _| !s.is_running());
    h.session.read_with(cx, |s, cx| {
        assert_eq!(s.input().read(cx).text(cx), "segundo")
    });
}

#[gpui::test]
fn leader_p_cycles_the_permission_mode(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    cx.simulate_keystrokes("ctrl-g p");
    h.session.read_with(cx, |s, cx| {
        assert_eq!(s.controller.permission_mode(), PermissionMode::Ask.next());
        assert_eq!(
            s.status().read(cx).state().permission_mode(),
            PermissionMode::Ask.next()
        );
    });
}

#[gpui::test]
fn leader_m_puts_model_in_the_prompt_and_esc_keeps_it_for_one_turn(cx: &mut TestAppContext) {
    let (h, cx) = harness(vec![ScriptedResponse::text("ok")], cx);
    cx.simulate_keystrokes("ctrl-g m");
    h.session.read_with(cx, |s, cx| {
        assert_eq!(s.input().read(cx).text(cx), "/model ");
    });
    cx.simulate_input("opus");
    cx.simulate_keystrokes("escape enter");
    cx.run_until_parked();
    h.session
        .read_with(cx, |s, _| assert_eq!(s.model_override(), Some("opus")));

    send("hola", cx);
    wait_until(&h, cx, "the turn", |s, _| !s.is_running());
    h.session.read_with(cx, |s, _| {
        assert_eq!(s.model_override(), None, "one turn only")
    });
    let model = h.llm.last_request().map(|r| r.model.spec.id);
    assert_eq!(model, Some(ModelPolicy::default().expand("opus")));
}

#[gpui::test]
fn the_model_popup_lists_the_catalog_filters_and_saves(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    send("/model", cx);
    cx.run_until_parked();
    h.session.read_with(cx, |s, cx| {
        let input = s.input().read(cx);
        let Some(ModelPopup::Entries(entries)) = input.model_popup(cx) else {
            panic!("the popup lists the catalog");
        };
        assert!(
            entries
                .iter()
                .any(|c| c.model.as_str() == "opencode-go:kimi-k3")
        );
        // Claude aliases: no provider here serves them.
        assert!(
            entries.iter().all(|c| c.model.provider().is_some()),
            "{entries:?}"
        );
    });
    cx.simulate_input("kimi");
    h.session.read_with(cx, |s, cx| {
        let Some(ModelPopup::Entries(entries)) = s.input().read(cx).model_popup(cx) else {
            panic!("still entries");
        };
        assert_eq!(entries.len(), 1, "{entries:?}");
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(*h.logins.lock().unwrap(), ["model opencode-go:kimi-k3"]);
    assert_eq!(
        *h.reopens.borrow(),
        [SessionEvent::Reopen {
            notice: Some((
                NoticeLevel::Info,
                "model `opencode-go:kimi-k3` selected".into()
            )),
        }]
    );
    h.session.read_with(cx, |s, _| {
        assert_eq!(s.model_override(), None, "a saved pick is not an override");
    });
}

#[gpui::test]
fn model_set_saves_and_model_clear_drops_the_override(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    send("/model opus", cx);
    cx.run_until_parked();
    h.session
        .read_with(cx, |s, _| assert_eq!(s.model_override(), Some("opus")));
    send("/model clear", cx);
    cx.run_until_parked();
    h.session
        .read_with(cx, |s, _| assert_eq!(s.model_override(), None));
    send("/model set opencode-go:glm-5.3", cx);
    cx.run_until_parked();
    assert_eq!(*h.logins.lock().unwrap(), ["model opencode-go:glm-5.3"]);
    assert_eq!(h.reopens.borrow().len(), 1);
}

#[gpui::test]
fn plugin_modals_open_over_the_window_and_close(cx: &mut TestAppContext) {
    use domain::block::CustomNode;
    use domain::modal::{ModalId, ModalSpec};
    let (h, cx) = harness(Vec::new(), cx);
    let id = ModalId::new("cov/report");
    h.sink.emit(DomainEvent::ModalOpened {
        spec: ModalSpec {
            id: id.clone(),
            plugin: "cov".into(),
            title: "Report".into(),
            width: domain::modal::Percent::FULL,
            height: domain::modal::Percent::FULL,
            position: domain::modal::ModalPosition::CENTER,
            content: CustomNode::Markdown {
                source: "# Coverage".into(),
            },
        },
    });
    cx.run_until_parked();
    let modal = h.session.read_with(cx, |s, _| s.modal().clone());
    modal.read_with(cx, |m, _| assert_eq!(m.ids(), std::slice::from_ref(&id)));
    assert!(blocks(&h, cx).is_empty(), "modals are not timeline blocks");
    // Esc closes it and the input gets the focus back.
    cx.simulate_keystrokes("escape");
    modal.read_with(cx, |m, _| assert!(!m.is_open()));
    cx.update(|window, cx| {
        let input = h.session.read(cx).input().focus_handle(cx);
        assert!(input.contains_focused(window, cx));
    });
    h.sink.emit(DomainEvent::ModalOpened {
        spec: ModalSpec {
            id: id.clone(),
            plugin: "cov".into(),
            title: "Report".into(),
            width: domain::modal::Percent::FULL,
            height: domain::modal::Percent::FULL,
            position: domain::modal::ModalPosition::CENTER,
            content: CustomNode::Text { text: "x".into() },
        },
    });
    cx.run_until_parked();
    h.session
        .update_in(cx, |s, window, cx| s.command("modal close", window, cx));
    modal.read_with(cx, |m, _| assert!(!m.is_open()));
}

#[gpui::test]
fn commands_set_mode_and_model_and_clear(cx: &mut TestAppContext) {
    let (h, cx) = harness(vec![ScriptedResponse::text("ok")], cx);
    send("hola", cx);
    wait_until(&h, cx, "the turn", |s, _| !s.is_running());
    assert!(!blocks(&h, cx).is_empty());

    send("/mode plan", cx);
    send("/model opus", cx);
    send("/clear", cx);
    cx.run_until_parked();
    h.session.read_with(cx, |s, _| {
        assert_eq!(s.controller.permission_mode(), PermissionMode::Plan);
        assert_eq!(s.model_override(), Some("opus"));
    });
    assert!(blocks(&h, cx).is_empty(), "/clear empties the timeline");
}

#[gpui::test]
fn clear_during_a_turn_interrupts_it_and_resets_once_it_ends(cx: &mut TestAppContext) {
    let script = vec![
        ScriptedResponse::text("hola mundo cruel").hang_after(4),
        ScriptedResponse::text("nuevo"),
    ];
    let (h, cx) = harness(script, cx);
    send("saluda", cx);
    wait_until(&h, cx, "the partial answer", |s, cx| {
        s.timeline()
            .read(cx)
            .state()
            .entries()
            .iter()
            .filter_map(|e| text_of(&e.block.kind))
            .any(|text| text.starts_with("hola"))
    });

    send("/clear", cx);
    wait_until(&h, cx, "the interrupted turn", |s, _| !s.is_running());
    cx.run_until_parked();
    assert_eq!(finished(&h), [StopReason::Interrupted]);
    assert!(blocks(&h, cx).is_empty(), "the timeline was cleared");
    let session = h.session.clone();
    assert!(
        cx.update(|window, cx| session.read(cx).input().read(cx).owns_focus(window, cx)),
        "the prompt keeps the focus"
    );

    // The session starts over: the model sees only the new prompt.
    send("otra", cx);
    wait_until(&h, cx, "the new turn", |s, _| !s.is_running());
    let kinds = blocks(&h, cx);
    assert_eq!(
        kinds.iter().filter_map(text_of).collect::<Vec<_>>(),
        ["> otra\n", "nuevo"]
    );
    let last = h.llm.last_request().expect("a request");
    assert_eq!(last.messages.len(), 1, "{last:?}");
}

#[gpui::test]
fn a_resumed_history_is_shown_before_new_blocks(cx: &mut TestAppContext) {
    let (h, cx) = harness_with(
        vec![ScriptedResponse::text("sigo")],
        vec![
            prompt_block("antes"),
            Block::new(BlockKind::Text {
                markdown: "respuesta".into(),
            }),
        ],
        cx,
    );
    send("después", cx);
    wait_until(&h, cx, "the turn", |s, _| !s.is_running());
    let kinds = blocks(&h, cx);
    assert_eq!(
        kinds.iter().filter_map(text_of).collect::<Vec<_>>(),
        ["> antes\n", "respuesta", "> después\n", "sigo"]
    );
}

#[gpui::test]
fn a_lua_mapping_runs_the_command_it_asks_for(cx: &mut TestAppContext) {
    let (h, cx) = harness(vec![ScriptedResponse::text("ok")], cx);
    send("hola", cx);
    wait_until(&h, cx, "the turn", |s, _| !s.is_running());
    assert!(!blocks(&h, cx).is_empty());
    cx.simulate_keystrokes("ctrl-g x");
    cx.run_until_parked();
    assert!(blocks(&h, cx).is_empty(), "app.cmd(\"clear\") ran");
}

#[gpui::test]
fn a_controller_command_sends_a_prompt_with_its_role(cx: &mut TestAppContext) {
    let (h, cx) = harness(vec![ScriptedResponse::text("sin riesgos")], cx);
    cx.simulate_input("/review todo");
    cx.simulate_keystrokes("enter");
    wait_until(&h, cx, "the turn", |s, _| {
        !s.is_running() && h.llm.remaining() == 0
    });
    let request = h.llm.last_request().unwrap();
    assert_eq!(request.model.role, ModelRole::Plan);
    let kinds = blocks(&h, cx);
    assert_eq!(
        kinds.iter().filter_map(text_of).next(),
        Some("> revisa todo\n")
    );
}

#[gpui::test]
fn a_command_calling_itself_stops(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    cx.simulate_input("/loop");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    h.session.read_with(cx, |s, _| assert!(!s.is_running()));
}

#[gpui::test]
fn a_file_cited_by_a_block_is_referenced_in_the_prompt(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    cx.update(|_, cx| {
        crate::blocks::sources::emit(
            BlockEvent::OpenFile {
                path: WorkspacePath::parse("src/lib.rs").unwrap(),
                line: Some(7),
            },
            cx,
        );
    });
    cx.run_until_parked();
    let text = h.session.read_with(cx, |s, cx| s.input().read(cx).text(cx));
    assert_eq!(text, "@src/lib.rs:7 ");
}

fn help_view(h: &Harness, cx: &mut VisualTestContext) -> Option<Entity<HelpView>> {
    let modal = h.session.read_with(cx, |s, _| s.modal().clone());
    modal.read_with(cx, |m, _| {
        m.view(&help_modal_id())
            .and_then(|view| view.clone().downcast::<HelpView>().ok())
    })
}

#[gpui::test]
fn f1_opens_the_help_and_esc_closes_it(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    cx.simulate_keystrokes("f1");
    cx.run_until_parked();
    let view = help_view(&h, cx).expect("the help is open");
    view.read_with(cx, |v, _| {
        assert_eq!(v.section(), Section::Commands);
        let names: Vec<_> = v
            .snapshot()
            .commands
            .iter()
            .map(|c| c.name.clone())
            .collect();
        assert!(names.contains(&"help".to_owned()), "{names:?}");
        assert!(v.snapshot().keys.iter().any(|k| k.keys == "<F1>"));
        assert!(
            v.snapshot()
                .models
                .iter()
                .any(|m| m.name == "permission mode" && m.value == "ask")
        );
    });
    cx.update(|window, cx| {
        assert!(
            view.focus_handle(cx).contains_focused(window, cx),
            "the help has the focus"
        );
    });
    // Number keys switch tabs; Tab goes on.
    cx.simulate_keystrokes("2");
    view.read_with(cx, |v, _| assert_eq!(v.section(), Section::Keys));
    cx.simulate_keystrokes("8 tab");
    view.read_with(cx, |v, _| assert_eq!(v.section(), Section::Commands));
    cx.simulate_keystrokes("j j");
    view.read_with(cx, |v, _| assert_eq!(v.selected(), 2));
    cx.simulate_keystrokes("k y");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("/model"));

    cx.simulate_keystrokes("escape");
    assert!(help_view(&h, cx).is_none(), "Esc closes it");
    cx.update(|window, cx| {
        let input = h.session.read(cx).input().focus_handle(cx);
        assert!(input.contains_focused(window, cx), "the focus is back");
    });
}

#[gpui::test]
fn leader_h_opens_the_help_and_typing_filters(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    cx.simulate_keystrokes("ctrl-g h");
    cx.run_until_parked();
    let view = help_view(&h, cx).expect("F1 opens the help");
    cx.simulate_keystrokes("/");
    cx.update(|window, cx| assert!(view.read(cx).is_searching(window, cx)));
    cx.simulate_input("block.toggle");
    cx.run_until_parked();
    view.read_with(cx, |v, cx| {
        assert_eq!(v.query(cx), "block.toggle");
        let f = v.filtered();
        assert_eq!(f.commands.len(), 0);
        assert_eq!(f.keys.len(), 2, "block.toggle and block.toggle_view");
        // The search moved to the section with matches.
        assert_eq!(v.section(), Section::Keys);
    });
    // Down moves while typing; Enter goes back to the list.
    cx.simulate_keystrokes("down enter");
    cx.update(|window, cx| {
        let v = view.read(cx);
        assert_eq!(v.selected(), 1);
        assert!(!v.is_searching(window, cx));
    });
    cx.simulate_keystrokes("escape");
    assert!(help_view(&h, cx).is_none());
    h.session
        .read_with(cx, |s, cx| assert!(!s.modal().read(cx).is_open()));
    cx.update(|window, cx| {
        let input = h.session.read(cx).input().focus_handle(cx);
        assert!(input.contains_focused(window, cx), "back in the prompt");
    });
}

#[gpui::test]
fn the_focus_cycles_and_typing_or_esc_brings_it_back(cx: &mut TestAppContext) {
    let (h, cx) = harness(vec![ScriptedResponse::text("uno")], cx);
    send("hola", cx);
    wait_until(&h, cx, "the turn", |s, _| !s.is_running());
    let in_input = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let input = h.session.read(cx).input().focus_handle(cx);
            input.contains_focused(window, cx)
        })
    };
    let in_timeline = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let timeline = h.session.read(cx).timeline().focus_handle(cx);
            timeline.contains_focused(window, cx)
        })
    };
    cx.simulate_keystrokes("ctrl-tab");
    assert!(in_timeline(cx), "Ctrl+Tab moves to the timeline");
    let selected = |cx: &mut VisualTestContext| {
        h.session
            .read_with(cx, |s, cx| s.timeline().read(cx).state().selected())
    };
    let last = selected(cx);
    assert!(last.is_some(), "a block is selected on entering");
    cx.simulate_keystrokes("up");
    assert_ne!(selected(cx), last, "arrows move the selection");
    // Esc goes back to the prompt.
    cx.simulate_keystrokes("escape");
    assert!(in_input(cx));
    // Typing in the timeline types into the prompt.
    cx.simulate_keystrokes("ctrl-tab");
    assert!(in_timeline(cx));
    cx.simulate_input("x");
    assert!(in_input(cx));
    h.session
        .read_with(cx, |s, cx| assert_eq!(s.input().read(cx).text(cx), "x"));
    // Shortcuts work from the timeline too.
    cx.simulate_keystrokes("ctrl-tab ctrl-g p");
    h.session.read_with(cx, |s, _| {
        assert_eq!(s.controller.permission_mode(), PermissionMode::Ask.next());
    });
}

#[gpui::test]
fn esc_closes_the_outline_before_focusing_the_prompt(cx: &mut TestAppContext) {
    let (h, cx) = harness(vec![ScriptedResponse::text("uno")], cx);
    send("hola", cx);
    wait_until(&h, cx, "the turn", |s, _| !s.is_running());
    let timeline = h.session.read_with(cx, |s, _| s.timeline().clone());
    timeline.update_in(cx, |t, window, cx| t.toggle_outline(window, cx));
    cx.run_until_parked();
    let in_input = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let input = h.session.read(cx).input().focus_handle(cx);
            input.contains_focused(window, cx)
        })
    };
    assert!(timeline.read_with(cx, |t, _| t.outline_open()));
    assert!(!in_input(cx), "the open menu takes the focus");
    cx.simulate_keystrokes("escape");
    assert!(
        !timeline.read_with(cx, |t, _| t.outline_open()),
        "Esc closes the menu"
    );
    assert!(!in_input(cx), "the first Esc only closes the menu");
    cx.simulate_keystrokes("escape");
    assert!(in_input(cx), "a second Esc goes back to the prompt");
}

#[gpui::test]
fn a_focused_block_widget_gets_esc_and_its_keys(cx: &mut TestAppContext) {
    use domain::devops::flame::{FlameTree, ProfileFormat};
    let mut tree = FlameTree::new();
    tree.add(["main", "parse"], 30);
    tree.add(["idle"], 10);
    let spec = tree.finish(ProfileFormat::Folded, "samples");
    let block = Block::new(BlockKind::FlameGraph(Box::new(spec.clone())));
    let id = block.id;
    let (h, cx) = harness_with(Vec::new(), vec![block], cx);
    cx.run_until_parked();
    let flame = cx.update(|window, cx| {
        crate::blocks::flame::view(id, &spec, crate::timeline::NO_REV, window, cx)
    });
    flame.update_in(cx, |f, window, cx| {
        f.zoom_to(1, cx);
        window.focus(&f.focus_handle(cx), cx);
    });
    cx.run_until_parked();
    let prompt =
        |cx: &mut VisualTestContext| h.session.read_with(cx, |s, cx| s.input().read(cx).text(cx));
    let in_input = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let input = h.session.read(cx).input().focus_handle(cx);
            input.contains_focused(window, cx)
        })
    };
    cx.simulate_keystrokes("escape");
    assert_eq!(flame.read_with(cx, |f, _| f.zoom()), 0, "Esc zooms out");
    assert!(!in_input(cx), "the widget took the Esc");
    // A key the widget does not take still lands in the prompt.
    cx.simulate_keystrokes("x");
    assert_eq!(prompt(cx), "x");
    assert!(in_input(cx));
}

#[gpui::test]
fn a_focused_list_widget_gets_the_arrows_and_enter(cx: &mut TestAppContext) {
    use domain::devops::logs::{LogFormat, LogSpec};
    let list: domain::widget::list::ListSpec = serde_json::from_value(serde_json::json!({
        "items": [
            { "text": "one", "fields": { "k": "v" } },
            { "text": "two", "fields": { "k": "v" } },
            { "text": "three" },
        ]
    }))
    .unwrap_or_else(|e| panic!("{e}"));
    let spec = LogSpec {
        path: None,
        format: LogFormat::Json,
        total_lines: 3,
        truncated: false,
        list: list.clone(),
        histogram: None,
    };
    let block = Block::new(BlockKind::Logs(Box::new(spec)));
    let id = block.id;
    let (h, cx) = harness_with(Vec::new(), vec![block], cx);
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let list = cx.update(|window, cx| {
        crate::widgets::list::view(
            crate::blocks::custom::node_id(id, 0),
            &list,
            crate::timeline::NO_REV,
            window,
            cx,
        )
    });
    list.update_in(cx, |l, window, cx| {
        window.focus(&l.focus_handle().clone(), cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("down down enter");
    list.read_with(cx, |l, _| {
        assert_eq!(l.selected(), Some(1), "the arrows reach the list");
        assert!(l.is_open(1), "and so does Enter");
    });
    h.session.read_with(cx, |s, cx| {
        assert_eq!(
            s.input().read(cx).text(cx),
            "",
            "nothing reached the prompt"
        );
    });
}

#[gpui::test]
fn the_picker_closes_by_shortcut_click_outside_and_esc(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    let mode =
        |cx: &mut VisualTestContext| h.session.read_with(cx, |s, cx| s.picker.read(cx).mode());
    let in_input = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let input = h.session.read(cx).input().focus_handle(cx);
            input.contains_focused(window, cx)
        })
    };
    // The shortcut toggles it; the other one switches the mode.
    cx.simulate_keystrokes("ctrl-g f f");
    assert_eq!(mode(cx), Some(crate::picker::PickerMode::Files));
    cx.simulate_keystrokes("ctrl-g f g");
    assert_eq!(mode(cx), Some(crate::picker::PickerMode::Grep));
    cx.simulate_keystrokes("ctrl-g f g");
    assert_eq!(mode(cx), None, "the same shortcut closes it");
    assert!(in_input(cx));
    assert_eq!(
        h.session.read_with(cx, |s, cx| s.input().read(cx).text(cx)),
        "",
        "the keys after the leader are not typed"
    );
    // A click on the backdrop closes it.
    cx.simulate_keystrokes("ctrl-g f f");
    cx.run_until_parked();
    let backdrop = cx.debug_bounds("picker-backdrop").expect("backdrop drawn");
    let corner = backdrop.origin + gpui::point(gpui::px(4.), gpui::px(4.));
    cx.simulate_click(corner, gpui::Modifiers::none());
    assert_eq!(mode(cx), None, "a click outside closes it");
    // So does its close button.
    cx.simulate_keystrokes("ctrl-g f f");
    cx.run_until_parked();
    let close = cx.debug_bounds("picker-close").expect("close drawn");
    cx.simulate_click(close.center(), gpui::Modifiers::none());
    assert_eq!(mode(cx), None, "the close button closes it");
    // Esc closes it with the focus outside its input.
    cx.simulate_keystrokes("ctrl-g f f");
    h.session.update_in(cx, |s, window, cx| {
        window.focus(&s.timeline().focus_handle(cx), cx);
    });
    cx.simulate_keystrokes("escape");
    assert_eq!(mode(cx), None, "Esc closes it from anywhere");
}

#[gpui::test]
fn the_palette_opens_the_pickers_and_their_alt_keys_reach_them(cx: &mut TestAppContext) {
    use crate::picker::PickerMode;
    let (h, cx) = harness(Vec::new(), cx);
    let picker = h.session.read_with(cx, |s, _| s.picker.clone());
    // The `/` palette lists them with their keys.
    cx.simulate_input("/picker");
    cx.run_until_parked();
    h.session.read_with(cx, |s, cx| {
        let rows = s.input().read(cx).palette(cx);
        let files = rows
            .iter()
            .find(|row| row.name == "picker.files")
            .expect("listed");
        assert!(
            files.description.ends_with("(Ctrl+G ff)"),
            "{}",
            files.description
        );
    });
    // Running it from the palette opens the picker.
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(
        picker.read_with(cx, |p, _| p.mode()),
        Some(PickerMode::Files)
    );
    h.session
        .update_in(cx, |s, window, cx| s.command("picker.grep", window, cx));
    assert_eq!(
        picker.read_with(cx, |p, _| p.mode()),
        Some(PickerMode::Grep)
    );
    // `Alt+…` flips the options without going to the keymap or being typed.
    cx.simulate_keystrokes("alt-c alt-w alt-p");
    picker.read_with(cx, |p, cx| {
        assert!(p.options().match_case && p.options().whole_word);
        assert!(!p.options().regex);
        assert!(!p.preview_enabled());
        assert_eq!(p.query(cx), "");
    });
    assert_eq!(
        h.session.read_with(cx, |s, cx| s.input().read(cx).text(cx)),
        ""
    );
    // A match is previewed from the file, through the file system.
    cx.simulate_keystrokes("alt-p");
    cx.simulate_input("add");
    cx.run_until_parked();
    cx.executor().advance_clock(crate::picker::SEARCH_DEBOUNCE);
    cx.run_until_parked();
    cx.executor()
        .advance_clock(crate::picker::preview::PREVIEW_DEBOUNCE);
    cx.run_until_parked();
    picker.read_with(cx, |p, _| {
        let preview = p.preview().expect("previewed");
        assert_eq!(preview.path.as_str(), "src/lib.rs");
        assert_eq!(preview.lines, ["pub fn add() {}"]);
        assert!(!preview.loading);
        assert_eq!(preview.match_index(), Some(0));
    });
}

#[gpui::test]
fn vim_keys_move_in_the_focused_timeline(cx: &mut TestAppContext) {
    let (h, cx) = harness(vec![ScriptedResponse::text("uno")], cx);
    send("hola", cx);
    wait_until(&h, cx, "the turn", |s, _| !s.is_running());
    let selected = |cx: &mut VisualTestContext| {
        h.session
            .read_with(cx, |s, cx| s.timeline().read(cx).state().selected())
    };
    let prompt =
        |cx: &mut VisualTestContext| h.session.read_with(cx, |s, cx| s.input().read(cx).text(cx));
    cx.simulate_keystrokes("ctrl-g w");
    let last = selected(cx);
    assert!(last.is_some());
    cx.simulate_keystrokes("k");
    assert_ne!(selected(cx), last, "k moves up");
    cx.simulate_keystrokes("shift-g");
    assert_eq!(selected(cx), last, "G goes to the last block");
    cx.simulate_keystrokes("g");
    assert_eq!(selected(cx), Some(0), "g goes to the first block");
    cx.simulate_keystrokes("j y");
    assert!(cx.read_from_clipboard().is_some(), "y copies the block");
    assert_eq!(prompt(cx), "", "vim keys are not typed");
    // Any other letter is still typed into the prompt.
    cx.simulate_keystrokes("x");
    assert_eq!(prompt(cx), "x");
}

#[gpui::test]
fn a_bang_line_is_the_shell_command(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    let notice = |cx: &mut VisualTestContext| {
        h.session.read_with(cx, |s, cx| {
            let now = cx.background_executor().now();
            s.status()
                .read(cx)
                .state()
                .notice(now)
                .map(|n| n.message.clone())
        })
    };
    send("/!git status -s", cx);
    cx.run_until_parked();
    assert_eq!(notice(cx).as_deref(), Some("ran [git status -s]"));
    send("/! ls", cx);
    cx.run_until_parked();
    assert_eq!(notice(cx).as_deref(), Some("ran [ls]"));
}

#[gpui::test]
fn the_palette_lists_the_commands(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    cx.simulate_input("/mo");
    h.session.read_with(cx, |s, cx| {
        let input = s.input().read(cx);
        let names: Vec<_> = input.palette(cx).iter().map(|r| r.name.clone()).collect();
        assert_eq!(names, ["model", "mode", "modal"]);
    });
}

#[gpui::test]
fn the_palette_hides_on_blur_and_on_a_click_outside(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    // Focus events are only sent to the active window.
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let shown = |cx: &mut VisualTestContext| {
        h.session
            .read_with(cx, |s, cx| !s.input().read(cx).palette(cx).is_empty())
    };
    cx.simulate_input("/mo");
    assert!(shown(cx));
    h.session.update_in(cx, |s, window, cx| {
        window.focus(&s.timeline().focus_handle(cx), cx);
    });
    cx.run_until_parked();
    assert!(!shown(cx), "the prompt lost the focus");
    cx.simulate_keystrokes("escape");
    cx.simulate_input("d");
    assert!(shown(cx), "typing shows it again");
    // A click on the timeline.
    cx.simulate_click(
        gpui::point(gpui::px(20.), gpui::px(20.)),
        gpui::Modifiers::none(),
    );
    assert!(!shown(cx), "a click outside hides it");
}

#[gpui::test]
fn help_command_opens_a_section_or_a_search(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    cx.simulate_input("/help models");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let view = help_view(&h, cx).expect("/help opens the help");
    view.read_with(cx, |v, _| assert_eq!(v.section(), Section::Models));
    cx.simulate_keystrokes("escape");
    h.session
        .update_in(cx, |s, window, cx| s.command("help clear", window, cx));
    cx.run_until_parked();
    let view = help_view(&h, cx).expect("a search opens it too");
    view.read_with(cx, |v, cx| {
        assert_eq!(v.query(cx), "clear");
        assert_eq!(v.section(), Section::Commands);
        let rows = v.rows();
        assert!(rows.iter().any(|r| r.copy == "/clear"), "{rows:?}");
    });
}

#[gpui::test]
fn an_unknown_command_points_to_the_help(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    cx.simulate_input("/frobnicate");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    h.session.read_with(cx, |s, cx| {
        let state = s.status().read(cx).state();
        let notice = state.notice(Instant::now()).map(|n| n.message.clone());
        assert_eq!(notice, Some(unknown_command_hint("frobnicate")));
    });
}

#[test]
fn file_references_name_the_line_of_a_match() {
    let path = WorkspacePath::parse("src/lib.rs").unwrap();
    assert_eq!(file_reference(&path, None), "@src/lib.rs ");
    assert_eq!(file_reference(&path, Some(3)), "@src/lib.rs:3 ");
    let spaced = WorkspacePath::parse("My Docs/a b.rs").unwrap();
    assert_eq!(file_reference(&spaced, Some(3)), "@\"My Docs/a b.rs\":3 ");
}

fn paste_png(h: &Harness, cx: &mut VisualTestContext) {
    let png = crate::input::attachments::tests::encoded(2, 2, image::ImageFormat::Png);
    let input = h.session.read_with(cx, |s, _| s.input().clone());
    input.update(cx, |input, cx| {
        input.attach_images(
            vec![gpui::Image::from_bytes(gpui::ImageFormat::Png, png)],
            cx,
        );
    });
    cx.run_until_parked();
}

fn image_blocks(h: &Harness, cx: &mut VisualTestContext) -> usize {
    blocks(h, cx)
        .iter()
        .filter(|kind| matches!(kind, BlockKind::Image { .. }))
        .count()
}

#[gpui::test]
fn chat_only_images_become_blocks_without_calling_the_model(cx: &mut TestAppContext) {
    let (h, cx) = harness(vec![], cx);
    paste_png(&h, cx);
    cx.simulate_keystrokes("ctrl-g i");
    let input = h.session.read_with(cx, |s, _| s.input().clone());
    input.read_with(cx, |input, _| {
        assert_eq!(input.image_mode(), ImageMode::ChatOnly);
    });
    send("the bug", cx);
    wait_until(&h, cx, "the image block", |s, cx| {
        s.timeline()
            .read(cx)
            .state()
            .entries()
            .iter()
            .any(|e| matches!(e.block.kind, BlockKind::Image { .. }))
    });
    assert!(h.llm.requests().is_empty(), "the model was called");
    assert_eq!(image_blocks(&h, cx), 1);
    assert!(
        blocks(&h, cx)
            .iter()
            .filter_map(text_of)
            .any(|t| t == "> the bug\n")
    );
    input.read_with(cx, |input, _| {
        assert!(input.images().is_empty());
        assert_eq!(input.image_mode(), ImageMode::Model);
    });
}

#[gpui::test]
fn model_images_go_with_the_prompt(cx: &mut TestAppContext) {
    let (h, cx) = harness(vec![ScriptedResponse::text("a red square")], cx);
    paste_png(&h, cx);
    send("what is it?", cx);
    wait_until(&h, cx, "the answer", |s, _| !s.is_busy());
    let request = h.llm.last_request().unwrap();
    let content = &request.messages[0].content;
    assert!(
        matches!(&content[0], ContentPart::Text { text, .. } if text == "what is it?"),
        "{content:?}"
    );
    assert!(matches!(
        &content[1],
        ContentPart::Image { media_type, .. } if media_type == "image/png"
    ));
}

fn prompt_of(h: &Harness, cx: &mut VisualTestContext) -> String {
    h.session.read_with(cx, |s, cx| s.input().read(cx).text(cx))
}

#[gpui::test]
fn the_leader_opens_the_theme_mode_and_outline_pickers(cx: &mut TestAppContext) {
    let (h, cx) = harness(vec![ScriptedResponse::text("uno")], cx);
    send("hola", cx);
    wait_until(&h, cx, "the turn", |s, _| !s.is_running());
    cx.simulate_keystrokes("ctrl-g shift-t");
    assert_eq!(prompt_of(&h, cx), "/theme ");
    cx.simulate_keystrokes("escape");
    h.session.update_in(cx, |s, window, cx| {
        s.input()
            .update(cx, |input, cx| input.set_text("", window, cx));
    });
    cx.simulate_keystrokes("ctrl-g shift-p");
    assert_eq!(prompt_of(&h, cx), "/mode ");
    let rows: Vec<String> = h.session.read_with(cx, |s, cx| {
        s.input()
            .read(cx)
            .palette(cx)
            .iter()
            .map(|row| row.name.clone())
            .collect()
    });
    assert_eq!(rows, ["mode ask", "mode auto-edit", "mode plan"]);
    // Enter on the chosen row sets that mode.
    cx.simulate_keystrokes("down enter");
    h.session.read_with(cx, |s, _| {
        assert_eq!(s.controller.permission_mode(), PermissionMode::AutoEdit);
    });
    let timeline = h.session.read_with(cx, |s, _| s.timeline().clone());
    cx.simulate_keystrokes("ctrl-g shift-o");
    assert!(timeline.read_with(cx, |t, _| t.outline_open()), "opened");
    cx.simulate_keystrokes("ctrl-g shift-o");
    assert!(!timeline.read_with(cx, |t, _| t.outline_open()), "closed");
}

#[gpui::test]
fn chat_keys_reach_the_window_and_focus_next_goes_through_the_chats(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    let chats = |h: &Harness| -> Vec<crate::chats::ChatsCommand> {
        h.reopens
            .borrow()
            .iter()
            .filter_map(|event| match event {
                SessionEvent::Chats(command) => Some(*command),
                _ => None,
            })
            .collect()
    };
    // The harness maps `<leader>x` to a Lua function: chat.delete is
    // left out here.
    cx.simulate_keystrokes("ctrl-g c ctrl-g n ctrl-g b ctrl-g , ctrl-g s");
    use crate::chats::ChatsCommand as C;
    assert_eq!(
        chats(&h),
        [C::New, C::Next, C::Prev, C::Rename, C::TogglePanel]
    );
    // The strip has no focus stop: the cycle skips it.
    h.session
        .update(cx, |s, _| s.set_sidebar(crate::chats::SidebarWidth::Strip));
    cx.simulate_keystrokes("ctrl-tab ctrl-tab");
    assert_eq!(chats(&h).len(), 5);
    h.session
        .update(cx, |s, _| s.set_sidebar(crate::chats::SidebarWidth::Full));
    cx.simulate_keystrokes("ctrl-tab ctrl-tab");
    assert_eq!(chats(&h).last(), Some(&C::Focus), "the timeline hands over");
}

#[gpui::test]
fn quitting_during_a_turn_asks_twice(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    let quits = Rc::new(std::cell::Cell::new(0));
    let counter = quits.clone();
    cx.update(|_, cx| {
        cx.on_action(move |_: &crate::app::Quit, _| counter.set(counter.get() + 1));
    });
    cx.simulate_keystrokes("secondary-q");
    assert_eq!(quits.get(), 1, "idle: quits at once");
    // A turn that never ends by itself.
    let (_tx, rx) = oneshot::channel::<()>();
    h.session.update(cx, |s, cx| {
        s.running = Some(CancelToken::new());
        s.turn = Some(cx.spawn(async move |_, _| {
            rx.await.ok();
        }));
    });
    cx.simulate_keystrokes("secondary-q");
    assert_eq!(quits.get(), 1, "the first ask only warns");
    assert!(h.session.read_with(cx, |s, _| s.quit_pending()));
    cx.simulate_keystrokes("secondary-q");
    assert_eq!(quits.get(), 2, "the second quits");
    // Over the help modal too.
    cx.simulate_keystrokes("f1");
    cx.run_until_parked();
    h.session.update(cx, |s, _| s.running = None);
    cx.simulate_keystrokes("secondary-q");
    assert_eq!(quits.get(), 3);
}

#[gpui::test]
fn the_leader_enter_gives_the_keys_to_the_block_widget_and_esc_back(cx: &mut TestAppContext) {
    use domain::devops::flame::{FlameTree, ProfileFormat};
    let mut tree = FlameTree::new();
    tree.add(["main", "parse"], 30);
    let spec = tree.finish(ProfileFormat::Folded, "samples");
    let block = Block::new(BlockKind::FlameGraph(Box::new(spec.clone())));
    let id = block.id;
    let (h, cx) = harness_with(Vec::new(), vec![block], cx);
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let flame = cx.update(|window, cx| {
        crate::blocks::flame::view(id, &spec, crate::timeline::NO_REV, window, cx)
    });
    let focused = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let s = h.session.read(cx);
            (
                flame.read(cx).focus_handle(cx).is_focused(window),
                s.timeline().focus_handle(cx).is_focused(window),
                s.input().focus_handle(cx).contains_focused(window, cx),
            )
        })
    };
    cx.simulate_keystrokes("ctrl-g enter");
    assert_eq!(focused(cx), (true, false, false), "the widget has the keys");
    cx.simulate_keystrokes("escape");
    assert_eq!(
        focused(cx),
        (false, true, false),
        "Esc: back to the timeline"
    );
    cx.simulate_keystrokes("escape");
    assert_eq!(focused(cx), (false, false, true), "then to the prompt");
    // A block without keys of its own says so.
    h.session.update(cx, |s, cx| {
        s.dispatch(
            DomainEvent::BlockAdded {
                block: Block::new(BlockKind::Markdown {
                    title: None,
                    source: "plain".into(),
                }),
            },
            cx,
        );
    });
    cx.simulate_keystrokes("ctrl-tab end ctrl-g enter");
    assert_eq!(focused(cx), (false, true, false), "the timeline keeps it");
}

#[test]
fn the_new_actions_have_descriptions_in_the_help() {
    let rows = crate::help::key_rows(&default_keymap(), |_| None);
    for action in [
        "turn.interrupt",
        "queue.edit",
        "app.quit",
        "window.fullscreen",
        "chat.new",
        "block.focus_widget",
        "permissions.open",
    ] {
        let row = rows.iter().find(|r| r.action == action).unwrap();
        assert_ne!(row.description, "unknown builtin action", "{action}");
    }
}

fn permissions_view(h: &Harness, cx: &mut VisualTestContext) -> Option<Entity<PermissionsView>> {
    h.session.read_with(cx, |s, cx| s.permissions_view(cx))
}

fn rule_texts(view: &Entity<PermissionsView>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |v, _| {
        v.rows().iter().map(|row| row.text.clone()).collect()
    })
}

fn rule(text: &str) -> PermissionRule {
    text.parse().unwrap()
}

#[gpui::test]
fn leader_a_lists_the_rules_and_d_and_p_change_them(cx: &mut TestAppContext) {
    use domain::permission::RuleScope;
    use std::path::Path;

    use crate::permissions::RuleGroup;

    let (h, cx) = harness(Vec::new(), cx);
    let ws = Path::new("/ws");
    h.rules_file.set_text(
        ws,
        "allow = [\"edit_file(src/*)\"]\ndeny = [\"run_command(git push *)\"]\n",
    );
    {
        let mut policy = h.permissions.lock().unwrap();
        policy.remember(rule("run_command(cargo test *)"));
        policy.remember(rule("ls"));
        for kept in h.rules_file.rules(ws) {
            policy.remember(kept);
        }
    }
    cx.simulate_keystrokes("ctrl-g shift-a");
    cx.run_until_parked();
    let view = permissions_view(&h, cx).expect("<leader>A opens /permissions");
    assert_eq!(
        rule_texts(&view, cx),
        [
            "run_command(cargo test *)",
            "ls",
            "edit_file(src/*)",
            "run_command(git push *)"
        ]
    );
    view.read_with(cx, |v, _| {
        let groups: Vec<_> = v.rows().iter().map(|row| row.group).collect();
        assert_eq!(
            groups,
            [
                RuleGroup::Session,
                RuleGroup::Session,
                RuleGroup::Project,
                RuleGroup::Deny
            ]
        );
        assert_eq!(
            v.listing().project_file.as_deref(),
            Some(Path::new("/ws/.crest/permissions.local.toml"))
        );
        assert_eq!(v.mode(), PermissionMode::Ask);
    });
    cx.update(|window, cx| {
        assert!(view.focus_handle(cx).contains_focused(window, cx));
    });

    // `p` moves the selected session rule to the project file.
    cx.simulate_keystrokes("p");
    cx.run_until_parked();
    let promoted = rule("run_command(cargo test *)").with_scope(RuleScope::Project);
    assert!(h.rules_file.rules(ws).contains(&promoted));
    assert!(h.permissions.lock().unwrap().rules.contains(&promoted));
    assert_eq!(
        rule_texts(&view, cx),
        [
            "ls",
            "run_command(cargo test *)",
            "edit_file(src/*)",
            "run_command(git push *)"
        ],
        "it moved to the Project group, in its place in the policy"
    );

    // `d` removes a session rule at once.
    cx.simulate_keystrokes("d");
    cx.run_until_parked();
    assert!(!h.permissions.lock().unwrap().rules.contains(&rule("ls")));
    assert_eq!(rule_texts(&view, cx).len(), 3);

    // A project rule asks first; another key keeps it.
    cx.simulate_keystrokes("down d");
    cx.run_until_parked();
    assert!(view.read_with(cx, |v, _| v.confirming().is_some()));
    cx.simulate_keystrokes("n");
    cx.run_until_parked();
    assert!(view.read_with(cx, |v, _| v.confirming().is_none()));
    assert_eq!(h.rules_file.rules(ws).len(), 3);
    // A second `d` deletes it from the file and the policy.
    cx.simulate_keystrokes("d d");
    cx.run_until_parked();
    let edit = rule("edit_file(src/*)").with_scope(RuleScope::Project);
    assert!(!h.rules_file.rules(ws).contains(&edit));
    assert!(!h.permissions.lock().unwrap().rules.contains(&edit));
    assert_eq!(
        rule_texts(&view, cx),
        ["run_command(cargo test *)", "run_command(git push *)"]
    );
    let status = view.read_with(cx, |v, _| v.status().map(str::to_owned));
    assert_eq!(
        status.as_deref(),
        Some("removed `edit_file(src/*)` from the project file")
    );

    // The filter box.
    cx.simulate_keystrokes("/");
    cx.simulate_input("push");
    cx.run_until_parked();
    assert_eq!(rule_texts(&view, cx), ["run_command(git push *)"]);
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| assert!(!view.read(cx).is_filtering(window, cx)));

    // `m` cycles the mode, for the status bar too.
    cx.simulate_keystrokes("m");
    cx.run_until_parked();
    assert_eq!(
        view.read_with(cx, |v, _| v.mode()),
        PermissionMode::AutoEdit
    );
    assert_eq!(
        h.session
            .read_with(cx, |s, _| s.controller.permission_mode()),
        PermissionMode::AutoEdit
    );

    cx.simulate_keystrokes("escape");
    assert!(permissions_view(&h, cx).is_none(), "Esc closes it");
    cx.update(|window, cx| {
        let input = h.session.read(cx).input().focus_handle(cx);
        assert!(input.contains_focused(window, cx), "the focus is back");
    });
}

#[gpui::test]
fn the_permissions_selection_stays_in_view(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    {
        let mut policy = h.permissions.lock().unwrap();
        for n in 0..60 {
            policy.remember(rule(&format!("run_command(tool{n} *)")));
        }
    }
    h.session
        .update_in(cx, |s, window, cx| s.command("permissions", window, cx));
    cx.run_until_parked();
    let view = permissions_view(&h, cx).expect("open");
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    cx.simulate_keystrokes("end");
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        assert_eq!(v.selected(), 59);
        assert!(crate::keyscroll::is_visible(v.scroll_handle(), 59));
        assert!(!crate::keyscroll::is_visible(v.scroll_handle(), 0));
    });
}

#[gpui::test]
fn slash_permissions_without_rules_says_how_to_add_one(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    cx.simulate_input("/permissions");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let view = permissions_view(&h, cx).expect("/permissions opens it");
    assert!(rule_texts(&view, cx).is_empty());
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    assert!(cx.debug_bounds("permissions-empty").is_some());
    // The mode line names the keys of permission.cycle.
    assert!(cx.debug_bounds("permissions-mode").is_some());
    // A file with problems is listed and not rewritten.
    h.rules_file
        .set_text(std::path::Path::new("/ws"), "allow = [\"bad(\"]\n");
    cx.simulate_keystrokes("escape");
    h.session
        .update_in(cx, |s, window, cx| s.command("permissions", window, cx));
    cx.run_until_parked();
    let view = permissions_view(&h, cx).expect("open again");
    assert_eq!(view.read_with(cx, |v, _| v.listing().warnings.len()), 1);
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    assert!(cx.debug_bounds("permissions-warnings").is_some());
}

#[gpui::test]
fn the_leader_shows_what_can_follow_until_a_key_esc_or_the_timeout(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    let which_key = |cx: &mut VisualTestContext| {
        h.session
            .read_with(cx, |s, cx| s.input().read(cx).which_key())
    };
    let drawn = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        cx.debug_bounds("which-key").is_some()
    };
    assert!(which_key(cx).is_empty());
    assert!(!drawn(cx));
    cx.simulate_keystrokes("ctrl-g");
    let next = which_key(cx);
    let what = |key: &str| {
        next.iter()
            .find(|n| n.key == key)
            .map(|n| n.what.clone())
            .unwrap_or_default()
    };
    assert_eq!(what("h"), "Open the help");
    assert_eq!(what("f"), "+2 more", "ff and fg start with f");
    assert_eq!(what("x"), "Lua function", "the harness maps <leader>x");
    assert!(drawn(cx), "the popup shows");
    // The next key of a longer mapping narrows it down.
    cx.simulate_keystrokes("f");
    let next = which_key(cx);
    let keys: Vec<&str> = next.iter().map(|n| n.key.as_str()).collect();
    assert_eq!(keys, ["f", "g"]);
    // Esc settles the prefix: the popup goes.
    cx.simulate_keystrokes("escape");
    assert!(which_key(cx).is_empty());
    assert!(!drawn(cx));
    // So does a pause.
    cx.simulate_keystrokes("ctrl-g");
    assert!(drawn(cx));
    cx.executor().advance_clock(Duration::from_millis(1100));
    cx.run_until_parked();
    assert!(which_key(cx).is_empty());
    assert!(!drawn(cx));
    // And a key that completes a mapping.
    cx.simulate_keystrokes("ctrl-g p");
    assert!(which_key(cx).is_empty());
}

#[gpui::test]
fn the_help_keys_filter_and_copy_a_remap_snippet(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    cx.simulate_keystrokes("f1");
    cx.run_until_parked();
    let view = help_view(&h, cx).expect("the help is open");
    cx.simulate_keystrokes("2 /");
    cx.simulate_input("picker.grep");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        assert_eq!(v.section(), Section::Keys);
        let rows = v.rows();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].tags, ["picker.grep", "default"]);
    });
    cx.simulate_keystrokes("c");
    let copied = cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .unwrap_or_default();
    assert!(
        copied.contains("app.keymap.set(\"<leader>fg\", \"picker.grep\")"),
        "{copied}"
    );
    assert!(
        copied.contains("[[bind]]\nkeys = \"<leader>fg\"\naction = \"picker.grep\""),
        "{copied}"
    );
    view.read_with(cx, |v, _| {
        assert!(v.status().is_some_and(|s| s.contains("remap snippet")));
    });
    // The source is searchable; a mapping of the config says so.
    cx.update(|window, cx| {
        view.update(cx, |v, cx| v.set_query("plugin x", window, cx));
    });
    view.read_with(cx, |v, _| {
        assert!(v.rows().is_empty(), "the harness maps no plugin keys");
    });
    cx.update(|window, cx| {
        view.update(cx, |v, cx| v.set_query("global lua", window, cx));
    });
    view.read_with(cx, |v, _| {
        let rows = v.rows();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].primary, "<C-g>x");
    });
    // A fixed key of a panel has no snippet.
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("before".into()));
    cx.update(|window, cx| {
        view.update(cx, |v, cx| v.set_query("Expand the row", window, cx));
    });
    view.read_with(cx, |v, _| {
        let rows = v.rows();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].tags, ["Help", "fixed"]);
    });
    cx.simulate_keystrokes("c");
    let clipboard = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(clipboard.as_deref(), Some("before"));
    view.read_with(cx, |v, _| {
        assert!(v.status().is_some_and(|s| s.contains("cannot be remapped")));
    });
}

#[gpui::test]
fn ctrl_c_in_the_picker_copies_its_selection_without_interrupting(cx: &mut TestAppContext) {
    let (h, cx) = harness(vec![ScriptedResponse::text("uno").hang_after(2)], cx);
    send("primero", cx);
    let llm = h.llm.clone();
    wait_until(&h, cx, "the turn to reach the model", move |_, _| {
        llm.remaining() == 0
    });
    assert!(h.session.read_with(cx, |s, _| s.is_running()));
    cx.simulate_keystrokes("ctrl-g f f");
    let picker = h.session.read_with(cx, |s, _| s.picker.clone());
    assert!(picker.read_with(cx, |p, _| p.is_open()));
    cx.simulate_input("abc");
    cx.simulate_keystrokes("shift-left shift-left");
    assert_eq!(
        picker.read_with(cx, |p, cx| p.selected_text(cx)).as_deref(),
        Some("bc")
    );
    cx.simulate_keystrokes("ctrl-c");
    cx.run_until_parked();
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("bc"));
    assert!(
        h.session.read_with(cx, |s, _| s.is_running()),
        "copying does not interrupt the turn"
    );
    assert!(picker.read_with(cx, |p, _| p.is_open()));
    // Without a selection, Ctrl+C interrupts as before.
    cx.simulate_keystrokes("right ctrl-c");
    wait_until(&h, cx, "the interrupted turn", |s, _| !s.is_running());
}

#[gpui::test]
fn the_welcome_screen_names_the_keys_of_the_keymap(cx: &mut TestAppContext) {
    use application_core::keymap::Platform;
    use application_core::keymap::layers::build_keymap;
    use application_core::ports::plugin::{KeyAction, KeymapSpec};
    let unbind = |lhs: &str| KeymapSpec {
        lhs: lhs.into(),
        action: KeyAction::Unmap,
        description: None,
        plugin: "config".into(),
    };
    let specs = [
        unbind("<C-Tab>"),
        KeymapSpec {
            lhs: "<F8>".into(),
            action: KeyAction::Builtin("focus.next".into()),
            description: None,
            plugin: "config".into(),
        },
        unbind("<leader>m"),
    ];
    let (keymap, warnings) = build_keymap(&specs, Some("<C-Space>"), Platform::current());
    assert!(warnings.is_empty(), "{warnings:?}");
    let (h, cx) = harness_keymap(keymap, cx);
    let welcome = h
        .session
        .read_with(cx, |s, cx| s.timeline().read(cx).welcome_keys().to_vec());
    let row = |keys: &str| {
        welcome
            .iter()
            .find(|(k, _)| k == keys)
            .map(|(_, what)| what.clone())
    };
    let shortcuts = row("Ctrl+Space").expect("the leader row");
    assert_eq!(
        shortcuts, "shortcuts: e tree · ff files · fg grep · j/k blocks · h help",
        "no model: its key was removed"
    );
    assert!(row("Ctrl+G").is_none(), "{welcome:?}");
    assert!(row("Ctrl+Tab").is_none(), "{welcome:?}");
    assert!(row("F8").is_some_and(|what| what.starts_with("move the focus")));
    assert!(row("Ctrl+Shift+C").is_some(), "{welcome:?}");
}

#[gpui::test]
fn a_failed_retry_toasts_then_waits_behind_the_mark_and_esc_returns_the_prompt(
    cx: &mut TestAppContext,
) {
    let (h, cx) = harness(Vec::new(), cx);
    assert!(cx.debug_bounds("info-mark").is_none(), "quiet while empty");
    h.session.update(cx, |s, cx| {
        s.dispatch(
            DomainEvent::Retrying {
                attempt: 1,
                delay_ms: 500,
            },
            cx,
        );
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("info-toast").is_some(), "the entry toasts");
    cx.executor().advance_clock(crate::info::TOAST_FOR);
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("info-toast").is_none(),
        "3 s later it parks"
    );
    let mark = cx.debug_bounds("info-mark").expect("the mark").center();
    cx.simulate_click(mark, gpui::Modifiers::none());
    cx.run_until_parked();
    assert!(cx.debug_bounds("info-panel").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("info-panel").is_none(), "Esc closes it");
    let focused = cx.update(|window, cx| {
        let input = h.session.read(cx).input().clone();
        input.read(cx).focus_handle(cx).contains_focused(window, cx)
    });
    assert!(focused, "the prompt has the keyboard back");
}

#[gpui::test]
fn the_tour_opens_from_the_command_and_escape_closes_it(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    assert!(h.session.read_with(cx, |s, _| s.tour_step().is_none()));
    send("/tour", cx);
    h.session.read_with(cx, |session, _| {
        assert_eq!(session.tour_step(), Some(crate::tour::Step::Welcome));
    });
    cx.update(|window, cx| {
        h.session.update(cx, |session, cx| {
            session.tour_act(crate::tour::Action::Next, window, cx);
        });
    });
    h.session.read_with(cx, |session, _| {
        assert_eq!(session.tour_step(), Some(crate::tour::Step::NewChat));
    });
    cx.update(|window, cx| {
        h.session.update(cx, |session, cx| {
            session.tour_act(crate::tour::Action::Back, window, cx);
        });
    });
    h.session.read_with(cx, |session, _| {
        assert_eq!(session.tour_step(), Some(crate::tour::Step::Welcome));
    });
    cx.simulate_keystrokes("escape");
    h.session
        .read_with(cx, |session, _| assert!(session.tour_step().is_none()));
}

#[gpui::test]
fn the_commands_step_opens_the_existing_slash_list(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    send("/tour", cx);
    for _ in 0..5 {
        cx.update(|window, cx| {
            h.session.update(cx, |session, cx| {
                session.tour_act(crate::tour::Action::Next, window, cx);
            });
        });
    }
    h.session.read_with(cx, |session, cx| {
        assert_eq!(session.tour_step(), Some(crate::tour::Step::Commands));
        assert_eq!(session.input().read(cx).text(cx), "/");
    });
    cx.update(|window, cx| {
        h.session.update(cx, |session, cx| {
            session.tour_act(crate::tour::Action::Back, window, cx);
        });
    });
    h.session.read_with(cx, |session, cx| {
        assert_eq!(session.tour_step(), Some(crate::tour::Step::Prompt));
        assert_eq!(session.input().read(cx).text(cx), "");
    });
}

#[gpui::test]
fn the_tour_opens_once_on_a_clear_session(cx: &mut TestAppContext) {
    let (h, cx) = harness_parts(
        Vec::new(),
        domain::conversation::Session::new("/ws", 0),
        Vec::new(),
        |_, _| {},
        |parts| parts.tutorial_seen = None,
        cx,
    );
    h.session.read_with(cx, |session, _| {
        assert_eq!(session.tour_step(), Some(crate::tour::Step::Welcome));
    });
}

// ------------------------------------------------------------------ /mcp

fn mcp_view(h: &Harness, cx: &mut VisualTestContext) -> Option<Entity<McpView>> {
    h.session.read_with(cx, |s, cx| s.mcp_view(cx))
}

fn mcp_names(view: &Entity<McpView>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |v, _| {
        v.rows()
            .iter()
            .map(|row| v.listing().servers[row.index].spec.name.clone())
            .collect()
    })
}

fn mcp_calls(h: &Harness) -> Vec<String> {
    h.mcp_calls.lock().unwrap().clone()
}

/// Runs `/<text>` as the palette would, even while a modal has the keys.
fn mcp_cmd(h: &Harness, cx: &mut VisualTestContext, text: &str) {
    h.session
        .update_in(cx, |session, window, cx| session.command(text, window, cx));
    cx.run_until_parked();
}

fn drawn(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    cx.debug_bounds(selector).is_some()
}

#[gpui::test]
fn slash_mcp_opens_the_manager_grouped_by_origin(cx: &mut TestAppContext) {
    use crate::mcp::model::Group;
    let (h, cx) = harness(Vec::new(), cx);
    send("/mcp", cx);
    cx.run_until_parked();
    let view = mcp_view(&h, cx).expect("/mcp opens the manager");
    assert_eq!(
        mcp_names(&view, cx),
        [
            "github",
            "filesystem",
            "linear",
            "browser",
            "postgres",
            "repo-tools"
        ]
    );
    view.read_with(cx, |v, _| {
        let groups: Vec<_> = v.rows().iter().map(|row| row.group).collect();
        assert_eq!(
            groups,
            [
                Group::Global,
                Group::Global,
                Group::Global,
                Group::Global,
                Group::Workspace,
                Group::Workspace
            ]
        );
        assert_eq!(v.selected(), 0);
        assert_eq!(v.tab(), McpTab::Overview);
        assert!(v.listing().can_edit);
    });
    cx.update(|window, cx| {
        assert!(view.focus_handle(cx).contains_focused(window, cx));
    });
    for selector in [
        "mcp-list",
        "mcp-row-0",
        "mcp-add",
        "mcp-detail",
        "mcp-detail-head",
        "mcp-actions",
        "mcp-tab-tools",
        "mcp-overview",
        "mcp-keys",
    ] {
        assert!(drawn(cx, selector), "{selector} is drawn");
    }
    assert!(
        mcp_calls(&h).is_empty(),
        "opening runs nothing: {:?}",
        mcp_calls(&h)
    );
}

#[gpui::test]
fn leader_s_opens_the_mcp_manager_and_esc_gives_the_prompt_back(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    cx.simulate_keystrokes("ctrl-g shift-s");
    cx.run_until_parked();
    let view = mcp_view(&h, cx).expect("<leader>S opens the manager");
    cx.update(|window, cx| {
        assert!(view.focus_handle(cx).contains_focused(window, cx));
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(mcp_view(&h, cx).is_none(), "Esc closes it");
    cx.update(|window, cx| {
        let input = h.session.read(cx).input().focus_handle(cx);
        assert!(
            input.contains_focused(window, cx),
            "the prompt has the focus back"
        );
    });
}

#[gpui::test]
fn tab_cycles_the_tabs_and_slash_mcp_tools_opens_the_tools_tab(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    send("/mcp", cx);
    cx.run_until_parked();
    let view = mcp_view(&h, cx).expect("the manager");
    cx.simulate_keystrokes("tab");
    view.read_with(cx, |v, _| assert_eq!(v.tab(), McpTab::Tools));
    cx.simulate_keystrokes("tab");
    view.read_with(cx, |v, _| assert_eq!(v.tab(), McpTab::Log));
    cx.simulate_keystrokes("tab");
    view.read_with(cx, |v, _| assert_eq!(v.tab(), McpTab::Overview));
    cx.simulate_keystrokes("shift-tab");
    view.read_with(cx, |v, _| assert_eq!(v.tab(), McpTab::Log));
    assert!(drawn(cx, "mcp-log-empty"), "nothing logged yet");

    // The manager is open: `/mcp tools github` only moves it.
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    send("/mcp tools github", cx);
    cx.run_until_parked();
    let view = mcp_view(&h, cx).expect("open again");
    view.read_with(cx, |v, _| {
        assert_eq!(v.tab(), McpTab::Tools);
        assert_eq!(
            v.selected_server().map(|s| s.spec.name.as_str()),
            Some("github")
        );
    });
    assert!(drawn(cx, "mcp-tool-0"));
    assert!(!drawn(cx, "mcp-param"), "folded");
    cx.simulate_keystrokes("o");
    assert!(drawn(cx, "mcp-param"), "o unfolds the first tool");
    cx.simulate_keystrokes("down");
    view.read_with(cx, |v, _| {
        assert_eq!(
            v.selected_server().map(|s| s.spec.name.as_str()),
            Some("filesystem")
        );
        assert_eq!(v.tab(), McpTab::Tools, "the tab stays");
    });
}

#[gpui::test]
fn a_opens_the_add_form_and_esc_leaves_the_form_but_keeps_the_modal(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    send("/mcp", cx);
    cx.run_until_parked();
    let view = mcp_view(&h, cx).expect("the manager");
    cx.simulate_keystrokes("a");
    cx.run_until_parked();
    view.read_with(cx, |v, _| assert!(v.form().is_some_and(|f| f.is_add())));
    assert!(drawn(cx, "mcp-form"));
    assert!(drawn(cx, "mcp-templates"));
    cx.update(|window, cx| {
        assert!(
            view.read(cx).field_focused(window, cx),
            "the name field has the focus"
        );
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        assert!(v.form().is_some(), "Esc only leaves the field")
    });
    cx.update(|window, cx| assert!(!view.read(cx).field_focused(window, cx)));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        assert!(v.form().is_none(), "Esc closes the form")
    });
    assert!(mcp_view(&h, cx).is_some(), "the modal stays");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(mcp_view(&h, cx).is_none(), "the third Esc closes the modal");
}

#[gpui::test]
fn ctrl_enter_validates_the_form_then_saves_and_selects_the_server(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    send("/mcp", cx);
    cx.run_until_parked();
    let view = mcp_view(&h, cx).expect("the manager");
    cx.simulate_keystrokes("a");
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-enter");
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        assert_eq!(
            v.form_error(),
            Some("the name takes letters, digits, - and _")
        );
    });
    assert!(drawn(cx, "mcp-form-error"));
    assert!(mcp_calls(&h).is_empty(), "nothing saved");

    cx.simulate_input("files");
    cx.simulate_keystrokes("ctrl-enter");
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        assert_eq!(v.form_error(), Some("a stdio server needs a command"));
    });
    cx.simulate_keystrokes("tab");
    cx.simulate_input("npx");
    cx.simulate_keystrokes("ctrl-enter");
    cx.run_until_parked();
    assert_eq!(mcp_calls(&h), ["save None files"]);
    view.read_with(cx, |v, _| {
        assert!(v.form().is_none(), "saved: the form closes");
        assert_eq!(
            v.selected_server().map(|s| s.spec.name.as_str()),
            Some("files"),
            "the new server is chosen"
        );
        assert!(v.status().is_some_and(|s| s.contains("saved")));
    });
    let saved = h
        .mcp
        .lock()
        .unwrap()
        .iter()
        .find(|s| s.spec.name == "files")
        .cloned();
    let saved = saved.expect("the controller has it");
    assert_eq!(saved.spec.origin, ConfigOrigin::Global);
    assert_eq!(saved.spec.source, McpSource::Json);
    match &saved.spec.transport {
        McpTransport::Stdio { command, .. } => assert_eq!(command, "npx"),
        other => panic!("{other:?}"),
    }
}

#[gpui::test]
fn e_prefills_the_edit_form_and_is_refused_for_init_lua_servers(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    send("/mcp github", cx);
    cx.run_until_parked();
    let view = mcp_view(&h, cx).expect("the manager");
    cx.simulate_keystrokes("e");
    cx.run_until_parked();
    view.read_with(cx, |v, cx| {
        let form = v.form().expect("the edit form");
        assert!(!form.is_add());
        assert_eq!(form.name(cx), "github");
        assert_eq!(
            form.kind,
            application_core::usecases::mcp_servers::McpKind::Http
        );
        assert!(form.oauth);
    });
    cx.simulate_keystrokes("escape escape");
    cx.run_until_parked();
    view.read_with(cx, |v, _| assert!(v.form().is_none()));
    cx.simulate_keystrokes("down");
    view.read_with(cx, |v, _| {
        assert_eq!(
            v.selected_server().map(|s| s.spec.name.as_str()),
            Some("filesystem")
        );
    });
    cx.simulate_keystrokes("e");
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        assert!(v.form().is_none(), "init.lua servers have no form");
        assert!(
            v.status().is_some_and(|s| s.contains("init.lua")),
            "{:?}",
            v.status()
        );
    });
    cx.simulate_keystrokes("d");
    view.read_with(cx, |v, _| {
        assert!(!v.confirming());
        assert!(v.status().is_some_and(|s| s.contains("remove it there")));
    });
}

#[gpui::test]
fn d_asks_first_enter_removes_and_esc_keeps(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    send("/mcp", cx);
    cx.run_until_parked();
    let view = mcp_view(&h, cx).expect("the manager");
    cx.simulate_keystrokes("d");
    view.read_with(cx, |v, _| assert!(v.confirming()));
    assert!(drawn(cx, "mcp-confirm"));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    view.read_with(cx, |v, _| assert!(!v.confirming(), "Esc keeps it"));
    assert!(mcp_view(&h, cx).is_some(), "and the modal stays");
    cx.simulate_keystrokes("d enter");
    cx.run_until_parked();
    assert_eq!(mcp_calls(&h), ["remove github"]);
    assert_eq!(
        mcp_names(&view, cx),
        ["filesystem", "linear", "browser", "postgres", "repo-tools"]
    );
    view.read_with(cx, |v, _| {
        assert_eq!(
            v.selected_server().map(|s| s.spec.name.as_str()),
            Some("filesystem")
        );
    });
}

#[gpui::test]
fn the_delete_question_belongs_to_its_server(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    send("/mcp", cx);
    cx.run_until_parked();
    let view = mcp_view(&h, cx).expect("the manager");
    cx.simulate_keystrokes("d");
    view.read_with(cx, |v, _| assert!(v.confirming()));
    // github goes away while the question shows: the selection moves on
    // to another server, and the question must not follow it.
    h.mcp.lock().unwrap().retain(|s| s.spec.name != "github");
    h.mcp_tx.unbounded_send(()).unwrap();
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        assert!(!v.confirming(), "the question closes with its server");
        assert_ne!(
            v.selected_server().map(|s| s.spec.name.as_str()),
            Some("github")
        );
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(
        mcp_calls(&h).iter().all(|c| !c.starts_with("remove")),
        "{:?}",
        mcp_calls(&h)
    );
}

#[gpui::test]
fn a_held_d_does_not_answer_and_only_enter_or_y_delete(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    send("/mcp", cx);
    cx.run_until_parked();
    let view = mcp_view(&h, cx).expect("the manager");
    cx.simulate_keystrokes("d");
    view.read_with(cx, |v, _| assert!(v.confirming()));
    // The key's repeat while it is held.
    cx.simulate_event(gpui::KeyDownEvent {
        keystroke: gpui::Keystroke::parse("d").unwrap(),
        is_held: true,
        prefer_character_input: false,
    });
    cx.run_until_parked();
    view.read_with(cx, |v, _| assert!(v.confirming(), "a repeat is no answer"));
    assert!(mcp_calls(&h).is_empty());
    // A second, separate `d` is no longer a yes either.
    cx.simulate_keystrokes("d");
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        assert!(!v.confirming());
        assert_eq!(v.status(), Some("kept the server"));
    });
    assert!(mcp_calls(&h).is_empty());
    cx.simulate_keystrokes("d y");
    cx.run_until_parked();
    assert_eq!(mcp_calls(&h), ["remove github"]);
    view.read_with(cx, |v, _| assert!(v.result("github").is_none()));
}

#[gpui::test]
fn the_cancel_button_keeps_the_server_like_esc(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    send("/mcp", cx);
    cx.run_until_parked();
    let view = mcp_view(&h, cx).expect("the manager");
    cx.simulate_keystrokes("d");
    assert!(drawn(cx, "mcp-confirm"));
    let cancel = cx
        .debug_bounds("mcp-confirm-cancel")
        .expect("the Cancel button");
    cx.simulate_click(cancel.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        assert!(!v.confirming());
        assert_eq!(v.status(), Some("kept the server"));
    });
    assert!(mcp_calls(&h).is_empty());
}

#[gpui::test]
fn the_delete_question_fits_a_small_window(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    cx.simulate_resize(gpui::size(gpui::px(640.), gpui::px(480.)));
    // A long `saved_in` is what pushed the buttons out of the card.
    {
        let mut servers = h.mcp.lock().unwrap();
        servers[0].saved_in =
            "/home/someone/with/a/rather/long/path/to/the/config/of/crest/mcp.json".into();
    }
    send("/mcp", cx);
    cx.run_until_parked();
    assert!(mcp_view(&h, cx).is_some());
    let inside = |cx: &mut VisualTestContext, selector: &'static str| {
        assert!(drawn(cx, selector), "{selector} is drawn");
        let card = cx.debug_bounds("modal-card").expect("the card");
        let it = cx.debug_bounds(selector).expect(selector);
        assert!(
            it.left() >= card.left() && it.right() <= card.right() && it.bottom() <= card.bottom(),
            "{selector} {it:?} leaves the card {card:?}"
        );
    };
    inside(cx, "mcp-delete");
    inside(cx, "mcp-edit");
    cx.simulate_keystrokes("d");
    inside(cx, "mcp-confirm-delete");
    inside(cx, "mcp-confirm-cancel");
}

#[gpui::test]
fn an_http_server_without_an_oauth_block_logs_in(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    {
        let mut servers = h.mcp.lock().unwrap();
        let linear = servers
            .iter_mut()
            .find(|s| s.spec.name == "linear")
            .expect("linear");
        if let McpTransport::Http { oauth, .. } = &mut linear.spec.transport {
            *oauth = None;
        }
    }
    send("/mcp linear", cx);
    cx.run_until_parked();
    let view = mcp_view(&h, cx).expect("the manager");
    cx.simulate_keystrokes("l");
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        assert_eq!(v.pending().get("linear"), Some(&McpAction::Login));
    });
    assert_eq!(mcp_calls(&h), ["act linear login"]);
}

#[gpui::test]
fn space_toggles_the_server_and_t_r_l_run_the_actions(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    send("/mcp", cx);
    cx.run_until_parked();
    let view = mcp_view(&h, cx).expect("the manager");
    cx.simulate_keystrokes("space");
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        assert_eq!(
            v.selected_server().map(|s| s.state.clone()),
            Some(McpServerState::Disabled)
        );
    });
    cx.simulate_keystrokes("space");
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        assert!(v.selected_server().is_some_and(McpServerInfo::enabled));
    });
    cx.simulate_keystrokes("t");
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        assert_eq!(
            v.result("github"),
            Some(&Ok("connected in 12 ms · 2 tools".to_owned()))
        );
    });
    assert!(drawn(cx, "mcp-result"));
    cx.simulate_keystrokes("r");
    cx.run_until_parked();
    assert_eq!(
        mcp_calls(&h),
        [
            "act github disable",
            "act github enable",
            "act github test",
            "act github restart"
        ]
    );

    // linear needs a login: `l` waits for the browser until it is cancelled.
    cx.simulate_keystrokes("down down l");
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        assert_eq!(v.pending().get("linear"), Some(&McpAction::Login));
    });
    assert!(drawn(cx, "mcp-banner-login"));
    let cancel = cx
        .debug_bounds("mcp-login-cancel")
        .expect("the Cancel button");
    cx.simulate_click(cancel.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        assert!(v.pending().is_empty(), "{:?}", v.pending())
    });
    assert!(mcp_calls(&h).ends_with(&[
        "act linear login".to_owned(),
        "act linear cancel-login".to_owned()
    ]));

    // `l` on a stdio server only hints.
    cx.simulate_keystrokes("down l");
    view.read_with(cx, |v, _| {
        assert!(
            v.status()
                .is_some_and(|s| s.contains("only http servers log in")),
            "{:?}",
            v.status()
        );
    });
}

#[gpui::test]
fn slash_mcp_subcommands_route_to_the_manager(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    send("/mcp add", cx);
    cx.run_until_parked();
    let view = mcp_view(&h, cx).expect("/mcp add opens the manager");
    view.read_with(cx, |v, _| assert!(v.form().is_some_and(|f| f.is_add())));
    // The modal has the keys: the commands below come from the palette's
    // path, as a plugin or a keymap would send them.
    mcp_cmd(&h, cx, "mcp postgres");
    view.read_with(cx, |v, _| {
        assert!(v.form().is_none(), "a server closes the form");
        assert_eq!(
            v.selected_server().map(|s| s.spec.name.as_str()),
            Some("postgres")
        );
    });
    assert!(drawn(cx, "mcp-banner"), "the failed banner");
    mcp_cmd(&h, cx, "mcp remove postgres");
    view.read_with(cx, |v, _| assert!(v.confirming()));
    mcp_cmd(&h, cx, "mcp restart browser");
    view.read_with(cx, |v, _| {
        assert!(
            v.status().is_some_and(|s| s.contains("turn the server on")),
            "a disabled server is not restarted: {:?}",
            v.status()
        );
    });
    assert!(mcp_calls(&h).is_empty());
    mcp_cmd(&h, cx, "mcp restart filesystem");
    assert_eq!(mcp_calls(&h), ["act filesystem restart"]);
    mcp_cmd(&h, cx, "mcp nope");
    view.read_with(cx, |v, _| {
        assert_eq!(v.status(), Some("no MCP server named nope"));
    });
    mcp_cmd(&h, cx, "mcp bogus x");
    let notice = h.session.read_with(cx, |s, cx| {
        let state = s.status().read(cx).state();
        state.notice(Instant::now()).map(|n| n.message.clone())
    });
    assert!(
        notice
            .as_deref()
            .is_some_and(|n| n.starts_with("usage: /mcp")),
        "{notice:?}"
    );
}

#[gpui::test]
fn the_filter_narrows_the_servers(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    send("/mcp", cx);
    cx.run_until_parked();
    let view = mcp_view(&h, cx).expect("the manager");
    cx.simulate_keystrokes("/");
    cx.update(|window, cx| assert!(view.read(cx).is_filtering(window, cx)));
    cx.simulate_input("git");
    cx.run_until_parked();
    assert_eq!(mcp_names(&view, cx), ["github"]);
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| assert!(!view.read(cx).is_filtering(window, cx)));
    cx.simulate_keystrokes("/");
    cx.simulate_keystrokes("escape");
    cx.update(|window, cx| assert!(!view.read(cx).is_filtering(window, cx)));
    assert!(
        mcp_view(&h, cx).is_some(),
        "Esc in the filter keeps the modal"
    );
}

#[gpui::test]
fn a_change_on_the_stream_refreshes_the_listing_and_the_dock_summary(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    let summaries = |h: &Harness| -> Vec<String> {
        h.reopens
            .borrow()
            .iter()
            .filter_map(|e| match e {
                SessionEvent::Mcp(summary) => Some(summary.text()),
                _ => None,
            })
            .collect()
    };
    // The summary of the start went out before the test listened; a
    // change brings a new one.
    h.mcp_tx.unbounded_send(()).unwrap();
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    assert_eq!(
        summaries(&h).last().map(String::as_str),
        Some("2 ok · 2 need you · 1 failed"),
        "{:?}",
        summaries(&h)
    );
    send("/mcp", cx);
    cx.run_until_parked();
    let view = mcp_view(&h, cx).expect("the manager");
    {
        let mut servers = h.mcp.lock().unwrap();
        for server in servers.iter_mut() {
            if server.spec.name == "postgres" {
                server.state = McpServerState::Ready { tool_count: 1 };
            }
        }
    }
    h.mcp_tx.unbounded_send(()).unwrap();
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        let postgres = v.listing().get("postgres").expect("still listed");
        assert_eq!(postgres.state, McpServerState::Ready { tool_count: 1 });
    });
    assert_eq!(
        summaries(&h).last().map(String::as_str),
        Some("3 ok · 2 need you"),
        "{:?}",
        summaries(&h)
    );
}

#[gpui::test]
fn the_plus_menu_row_opens_the_mcp_manager(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let button = cx.debug_bounds("prompt-mode-button").expect("the + button");
    cx.simulate_click(button.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert!(
        h.session
            .read_with(cx, |s, cx| s.input().read(cx).mode_menu_open())
    );
    // `Up` wraps to the last row (Log out); MCP servers is the one above.
    cx.simulate_keystrokes("up up enter");
    cx.run_until_parked();
    let view = mcp_view(&h, cx).expect("the row opens the manager");
    cx.update(|window, cx| {
        assert!(view.focus_handle(cx).contains_focused(window, cx));
    });
}

#[gpui::test]
fn the_plus_menu_logs_out_like_the_command(cx: &mut TestAppContext) {
    let (h, cx) = harness(Vec::new(), cx);
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let button = cx.debug_bounds("prompt-mode-button").expect("the + button");
    cx.simulate_click(button.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    // The last row, by a click.
    let row = cx.debug_bounds("mode-menu-7").expect("the Log out row");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert_eq!(
        *h.reopens.borrow(),
        [SessionEvent::Reopen {
            notice: Some((NoticeLevel::Info, "deleted".into()))
        }]
    );
    assert!(
        !h.session
            .read_with(cx, |s, cx| s.input().read(cx).mode_menu_open()),
        "the menu closed"
    );
}

// ---- chat documents ----

mod docs {
    use application_core::ports::docs::DocBases;
    use application_core::ports::store::{SessionStorePort as _, StoredSession};
    use application_core::usecases::docs::{DocAuthor, DocService};
    use application_testing::docs::InMemoryDocFiles;
    use application_testing::system::InMemorySessionStore;
    use domain::conversation::SessionId;
    use domain::doc::Doc;

    use super::*;
    use crate::docs::{DocPanel, DocView};
    use crate::input::{DocChip, DocPopup};
    use crate::timeline::{DocTarget, TimelineEvent};

    /// The documents of one saved chat over in-memory store and files.
    struct Rig {
        service: Arc<DocService>,
        files: Arc<InMemoryDocFiles>,
        session: SessionId,
    }

    impl Rig {
        fn new() -> Self {
            let store = Arc::new(InMemorySessionStore::new());
            let files = Arc::new(InMemoryDocFiles::new(DocBases {
                roots: vec!["/ws".into()],
                data_dir: Some("/data".into()),
            }));
            let service = Arc::new(DocService::new(
                store.clone(),
                files.clone(),
                Some("/data".into()),
                // Each write is a later change, so "newest first" is testable.
                || {
                    static CLOCK: std::sync::atomic::AtomicU64 =
                        std::sync::atomic::AtomicU64::new(1_000);
                    CLOCK.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                },
            ));
            let mut conversation = Conversation::new("/ws", 1);
            conversation.title = Some("Release".into());
            let session = conversation.id;
            futures::executor::block_on(store.save(StoredSession::new(conversation))).unwrap();
            Self {
                service,
                files,
                session,
            }
        }

        /// A doc of the chat, made before the window opens.
        fn doc(&self, title: &str) -> Doc {
            futures::executor::block_on(self.service.create_for(
                self.session,
                "/ws",
                Some(title.into()),
            ))
            .unwrap()
        }
    }

    /// A harness whose session is the chat of `rig`, with its docs.
    fn open_with<'a>(
        rig: &Rig,
        cx: &'a mut TestAppContext,
    ) -> (Harness, &'a mut VisualTestContext) {
        let (service, id) = (rig.service.clone(), rig.session.to_string());
        let script = vec![ScriptedResponse::text("done")];
        let (h, cx) = harness_parts(
            script,
            Conversation::new("/ws", 0),
            Vec::new(),
            |_, _| {},
            move |parts| {
                parts.docs = Some(service);
                parts.session_id = Some(id);
                parts.workspace_dir = Some(PathBuf::from("/ws"));
            },
            cx,
        );
        cx.run_until_parked();
        (h, cx)
    }

    fn panel(h: &Harness, cx: &mut VisualTestContext) -> Entity<DocPanel> {
        h.session.read_with(cx, |s, _| s.docs.panel.clone())
    }

    fn view(h: &Harness, cx: &mut VisualTestContext) -> DocView {
        h.session
            .read_with(cx, |s, cx| s.root.upgrade().unwrap().read(cx).doc_view())
    }

    fn shown_title(h: &Harness, cx: &mut VisualTestContext) -> Option<String> {
        let panel = panel(h, cx);
        panel.read_with(cx, |panel, _| panel.doc().map(|doc| doc.title.clone()))
    }

    fn command(h: &Harness, line: &str, cx: &mut VisualTestContext) {
        let session = h.session.clone();
        cx.update(|window, cx| session.update(cx, |s, cx| s.command(line, window, cx)));
        cx.run_until_parked();
    }

    fn notice(h: &Harness, cx: &mut VisualTestContext) -> Option<String> {
        h.session.read_with(cx, |s, cx| {
            s.status()
                .read(cx)
                .state()
                .notice(Instant::now())
                .map(|n| n.message.clone())
        })
    }

    fn text_of_doc(rig: &Rig, doc: &Doc) -> String {
        futures::executor::block_on(rig.service.read(doc.id))
            .unwrap()
            .1
    }

    #[gpui::test]
    fn typing_in_the_source_editor_edits_the_doc_and_not_the_prompt(cx: &mut TestAppContext) {
        let rig = Rig::new();
        rig.doc("Release notes");
        let (h, cx) = open_with(&rig, cx);
        command(&h, "doc Release notes", cx);
        command(&h, "doc source", cx);
        cx.run_until_parked();
        cx.simulate_input("abc");
        cx.run_until_parked();
        let panel = panel(&h, cx);
        assert!(panel.read_with(cx, |p, _| p.is_source()));
        assert_eq!(panel.read_with(cx, |p, _| p.text()), "abc");
        let input = h.session.read_with(cx, |s, _| s.input().clone());
        assert_eq!(input.read_with(cx, |i, cx| i.text(cx)), "");
        // Esc leaves the source and gives the keyboard back to the prompt.
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(!panel.read_with(cx, |p, _| p.is_source()));
        cx.simulate_input("x");
        assert_eq!(input.read_with(cx, |i, cx| i.text(cx)), "x");
        assert_eq!(panel.read_with(cx, |p, _| p.text()), "abc");
    }

    #[gpui::test]
    fn slash_doc_creates_a_doc_and_shows_it_beside_the_chat(cx: &mut TestAppContext) {
        let rig = Rig::new();
        let (h, cx) = open_with(&rig, cx);
        assert_eq!(view(&h, cx), DocView::Hidden);
        send("/doc", cx);
        cx.run_until_parked();
        assert_eq!(view(&h, cx), DocView::Split);
        assert_eq!(shown_title(&h, cx).as_deref(), Some("Release · notes"));
        let files = rig.files.files();
        assert_eq!(files.len(), 1);
        assert_eq!(
            files[0].0,
            format!("/ws/.crest/docs/{}", rig.session),
            "in the chat's folder of the project"
        );
        // A second `/doc` opens the same doc and does not make another.
        send("/doc", cx);
        cx.run_until_parked();
        assert_eq!(rig.files.files().len(), 1);
    }

    #[gpui::test]
    fn doc_find_opens_the_only_match_and_says_when_several_or_none_match(cx: &mut TestAppContext) {
        let rig = Rig::new();
        rig.doc("Release notes");
        rig.doc("Plan");
        let (h, cx) = open_with(&rig, cx);
        command(&h, "doc find rel", cx);
        assert_eq!(shown_title(&h, cx).as_deref(), Some("Release notes"));
        assert_eq!(view(&h, cx), DocView::Split);

        command(&h, "doc find zzz", cx);
        assert_eq!(notice(&h, cx).as_deref(), Some("no document matches “zzz”"));

        rig.doc("Release plan");
        command(&h, "doc find rel", cx);
        assert_eq!(
            notice(&h, cx).as_deref(),
            Some("2 documents match “rel”; pick one")
        );
        command(&h, "doc find", cx);
        assert_eq!(notice(&h, cx).as_deref(), Some("usage: /doc find <text>"));
        // A bare title opens it too.
        command(&h, "doc Plan", cx);
        assert_eq!(shown_title(&h, cx).as_deref(), Some("Plan"));
    }

    #[gpui::test]
    fn doc_use_puts_a_chip_on_the_prompt_and_the_next_turn_carries_the_doc(
        cx: &mut TestAppContext,
    ) {
        let rig = Rig::new();
        let doc = rig.doc("Release notes");
        let (h, cx) = open_with(&rig, cx);
        command(&h, "doc use", cx);
        let chips = h
            .session
            .read_with(cx, |s, cx| s.input().read(cx).doc_chips().to_vec());
        assert_eq!(
            chips,
            [DocChip::Reference {
                doc_id: doc.id,
                title: "Release notes".into()
            }]
        );
        send("make it shorter", cx);
        wait_until(&h, cx, "the turn to end", |s, _| !s.is_running());
        let requests = h.requests.lock().unwrap().clone();
        assert_eq!(requests.len(), 1);
        assert_eq!(
            requests[0].context,
            [format!(
                "The document to change is “Release notes” (doc id {}). \
                 Use doc_edit or doc_write on it.",
                doc.id
            )]
        );
        assert_eq!(requests[0].prompt, "make it shorter");
        let texts: Vec<String> = blocks(&h, cx)
            .iter()
            .filter_map(|kind| text_of(kind).map(str::to_owned))
            .collect();
        assert_eq!(texts[0], "> make it shorter\n\n↳ Release notes\n");
        h.session.read_with(cx, |s, cx| {
            assert!(
                s.input().read(cx).doc_chips().is_empty(),
                "the chip went with the message"
            );
        });
        // Without a document, nothing to reference.
        let (h2, cx) = open_with(&Rig::new(), cx);
        command(&h2, "doc use", cx);
        assert_eq!(notice(&h2, cx).as_deref(), Some("no document to reference"));
    }

    #[gpui::test]
    fn a_chip_is_removed_by_click_or_backspace_and_sent_with_its_passage(cx: &mut TestAppContext) {
        let rig = Rig::new();
        let doc = rig.doc("Plan");
        let (h, cx) = open_with(&rig, cx);
        let input = h.session.read_with(cx, |s, _| s.input().clone());
        input.update(cx, |input, cx| {
            input.add_doc_chip(
                DocChip::Selection {
                    doc_id: doc.id,
                    title: "Plan".into(),
                    passage: "old text".into(),
                },
                cx,
            );
            input.add_doc_chip(
                DocChip::Reference {
                    doc_id: doc.id,
                    title: "Plan".into(),
                },
                cx,
            );
        });
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert!(cx.debug_bounds("doc-chip-0").is_some());
        let remove = cx.debug_bounds("doc-chip-remove-0").expect("the ×");
        cx.simulate_click(remove.center(), gpui::Modifiers::none());
        assert_eq!(input.read_with(cx, |input, _| input.doc_chips().len()), 1);
        input.update_in(cx, |input, window, cx| input.focus(window, cx));
        cx.simulate_keystrokes("backspace");
        assert!(input.read_with(cx, |input, _| input.doc_chips().is_empty()));

        // A selection goes as the passage the reply should replace.
        let chip = DocChip::Selection {
            doc_id: doc.id,
            title: "Plan".into(),
            passage: "old text".into(),
        };
        input.update(cx, |input, cx| input.add_doc_chip(chip, cx));
        send("shorter", cx);
        wait_until(&h, cx, "the turn to end", |s, _| !s.is_running());
        let requests = h.requests.lock().unwrap().clone();
        assert_eq!(
            requests[0].context,
            [format!(
                "Selected passage of “Plan” (doc id {}):\nold text\n\
                 The reply should replace that passage with doc_edit.",
                doc.id
            )]
        );
    }

    #[gpui::test]
    fn add_to_doc_appends_to_the_doc_file_and_shows_it(cx: &mut TestAppContext) {
        let rig = Rig::new();
        let doc = rig.doc("Plan");
        let (h, cx) = open_with(&rig, cx);
        let timeline = h.session.read_with(cx, |s, _| s.timeline().clone());
        timeline.update(cx, |_, cx| {
            cx.emit(TimelineEvent::AddToDoc {
                markdown: "A **finding**".into(),
                target: DocTarget::Default,
                image: None,
            });
        });
        cx.run_until_parked();
        assert_eq!(text_of_doc(&rig, &doc), "A **finding**\n");
        assert_eq!(view(&h, cx), DocView::Split, "shown where it was hidden");
        assert_eq!(
            panel(&h, cx).read_with(cx, |p, _| p.text()),
            "A **finding**\n"
        );
        assert_eq!(notice(&h, cx).as_deref(), Some("added to “Plan”"));
        assert_eq!(
            panel(&h, cx).read_with(cx, |p, _| p.added_range()),
            Some(0..13),
            "the appended markdown is lit"
        );

        // `/doc add` takes the selected block; another add keeps one blank line.
        timeline.update(cx, |_, cx| {
            cx.emit(TimelineEvent::AddToDoc {
                markdown: "second".into(),
                target: DocTarget::Default,
                image: None,
            });
        });
        cx.run_until_parked();
        assert_eq!(text_of_doc(&rig, &doc), "A **finding**\n\nsecond\n");
        assert_eq!(
            panel(&h, cx).read_with(cx, |p, _| p.added_range()),
            Some(15..21)
        );

        // "Add to a new doc" starts another one.
        timeline.update(cx, |_, cx| {
            cx.emit(TimelineEvent::AddToDoc {
                markdown: "fresh".into(),
                target: DocTarget::New,
                image: None,
            });
        });
        cx.run_until_parked();
        assert_eq!(rig.files.files().len(), 2);
        assert_eq!(text_of_doc(&rig, &doc), "A **finding**\n\nsecond\n");
        command(&h, "doc add", cx);
        assert_eq!(
            notice(&h, cx).as_deref(),
            Some("select a block in the chat first")
        );
    }

    #[gpui::test]
    fn doc_add_on_a_selected_chart_saves_its_picture(cx: &mut TestAppContext) {
        use domain::block::{ChartKind, ChartSpec, Series};

        let rig = Rig::new();
        let doc = rig.doc("Plan");
        let (h, cx) = open_with(&rig, cx);
        h.session.update(cx, |s, cx| {
            s.dispatch(
                DomainEvent::BlockAdded {
                    block: Block::new(BlockKind::Chart(ChartSpec {
                        title: "Sales by month".into(),
                        kind: ChartKind::Bar,
                        labels: vec!["jan".into(), "feb".into()],
                        series: vec![Series {
                            name: "units".into(),
                            values: vec![3.0, 5.0],
                        }],
                    })),
                },
                cx,
            );
        });
        let timeline = h.session.read_with(cx, |s, _| s.timeline().clone());
        timeline.update(cx, |t, cx| {
            t.handle_action(&Action::builtin("block.last"), cx);
        });
        command(&h, "doc add", cx);
        cx.run_until_parked();
        let assets = rig.files.assets();
        assert_eq!(assets.len(), 1, "{assets:?}");
        let (_, name, bytes) = &assets[0];
        assert!(
            name.starts_with("sales-by-month-") && name.ends_with(".png"),
            "{name}"
        );
        assert_eq!(&bytes[..4], b"\x89PNG");
        let text = text_of_doc(&rig, &doc);
        assert_eq!(text, format!("![Sales by month](assets/{name})\n"));
    }

    #[gpui::test]
    fn add_to_doc_goes_to_the_doc_the_menu_row_names(cx: &mut TestAppContext) {
        let rig = Rig::new();
        let first = rig.doc("First");
        let second = rig.doc("Second");
        let (h, cx) = open_with(&rig, cx);
        let timeline = h.session.read_with(cx, |s, _| s.timeline().clone());
        // The timeline knows both docs, for its menu.
        let known = timeline.read_with(cx, |t, _| t.docs().len());
        assert_eq!(known, 2);
        timeline.update(cx, |_, cx| {
            cx.emit(TimelineEvent::AddToDoc {
                markdown: "to the second".into(),
                target: DocTarget::Doc(second.id),
                image: None,
            });
        });
        cx.run_until_parked();
        assert_eq!(text_of_doc(&rig, &second), "to the second\n");
        assert_eq!(text_of_doc(&rig, &first), "");
        assert_eq!(notice(&h, cx).as_deref(), Some("added to “Second”"));
        // And the first, though the second is the one shown.
        timeline.update(cx, |_, cx| {
            cx.emit(TimelineEvent::AddToDoc {
                markdown: "to the first".into(),
                target: DocTarget::Doc(first.id),
                image: None,
            });
        });
        cx.run_until_parked();
        assert_eq!(text_of_doc(&rig, &first), "to the first\n");
        assert_eq!(text_of_doc(&rig, &second), "to the second\n");
        // The doc written last is the newest change: first in the menu.
        let top = timeline.read_with(cx, |t, _| t.docs().first().map(|doc| doc.id));
        assert_eq!(top, Some(first.id));
    }

    #[gpui::test]
    fn a_doc_button_action_reaches_the_panel_through_the_session(cx: &mut TestAppContext) {
        let rig = Rig::new();
        let (h, cx) = open_with(&rig, cx);
        let run = |h: &Harness, name: &str, cx: &mut VisualTestContext| {
            let (session, action) = (h.session.clone(), Action::builtin(name));
            cx.update(|window, cx| session.update(cx, |s, cx| s.action(&action, window, cx)));
            cx.run_until_parked();
        };
        run(&h, "panel.doc", cx);
        let panel = panel(&h, cx);
        panel.update(cx, |p, cx| {
            p.page_editor().update(cx, |e, cx| e.set_cursor(0, cx));
        });
        run(&h, "doc.heading", cx);
        let text = panel.read_with(cx, |p, _| p.text());
        assert!(text.starts_with("## "), "{text:?}");
        // The diagram names do nothing while no diagram is open.
        run(&h, "diagram.cancel", cx);
        assert!(!panel.read_with(cx, |p, _| p.is_diagram_open()));
    }

    #[gpui::test]
    fn panel_doc_cycles_the_views_and_leaves_the_sidebar_alone(cx: &mut TestAppContext) {
        let rig = Rig::new();
        let (h, cx) = open_with(&rig, cx);
        let width_before = h.session.read_with(cx, |s, _| s.sidebar);
        let run = |h: &Harness, cx: &mut VisualTestContext| {
            let session = h.session.clone();
            cx.update(|window, cx| {
                session.update(cx, |s, cx| {
                    s.action(&Action::builtin("panel.doc"), window, cx);
                });
            });
            cx.run_until_parked();
        };
        for expected in [
            DocView::Split,
            DocView::Alone,
            DocView::Hidden,
            DocView::Split,
        ] {
            run(&h, cx);
            assert_eq!(view(&h, cx), expected);
            assert_eq!(h.session.read_with(cx, |s, _| s.sidebar), width_before);
        }
        assert_eq!(rig.files.files().len(), 1, "the first press made the doc");
        // `<leader>d` is the key of the action.
        run(&h, cx);
        run(&h, cx);
        assert_eq!(view(&h, cx), DocView::Hidden);
        cx.simulate_keystrokes("ctrl-g d");
        cx.run_until_parked();
        assert_eq!(view(&h, cx), DocView::Split);
        run(&h, cx);
        assert_eq!(view(&h, cx), DocView::Alone);
        // "show chat" in the strip brings the chat back beside the doc.
        let root = h.session.read_with(cx, |s, _| s.root.upgrade().unwrap());
        root.update(cx, |root, cx| {
            root.set_doc_view(DocView::Split, cx);
            cx.emit(crate::app::DocViewChanged(DocView::Split));
        });
        cx.run_until_parked();
        assert_eq!(
            panel(&h, cx).read_with(cx, |panel, _| panel.view()),
            DocView::Split
        );
    }

    #[gpui::test]
    fn what_the_agent_writes_reloads_the_panel_and_names_the_agent(cx: &mut TestAppContext) {
        let rig = Rig::new();
        let doc = rig.doc("Plan");
        let (h, cx) = open_with(&rig, cx);
        command(&h, "doc open Plan", cx);
        futures::executor::block_on(rig.service.save_by(
            doc.id,
            "from the agent",
            DocAuthor::Agent,
        ))
        .unwrap();
        cx.run_until_parked();
        let panel = panel(&h, cx);
        assert_eq!(panel.read_with(cx, |p, _| p.text()), "from the agent");
        assert!(
            panel
                .read_with(cx, |p, _| p.saved_label())
                .contains("agent"),
            "{}",
            panel.read_with(cx, |p, _| p.saved_label())
        );
        // A doc the agent creates opens by itself.
        let made = futures::executor::block_on(rig.service.create_with(
            rig.session,
            "Summary",
            "written by the agent",
            DocAuthor::Agent,
        ))
        .unwrap();
        cx.run_until_parked();
        assert_eq!(shown_title(&h, cx).as_deref(), Some("Summary"));
        assert_eq!(
            panel.read_with(cx, |p, _| p.doc().map(|d| d.id)),
            Some(made.id)
        );
    }

    #[gpui::test]
    fn the_palette_lists_the_matching_docs_and_the_export_formats(cx: &mut TestAppContext) {
        let rig = Rig::new();
        rig.doc("Release notes");
        rig.doc("Plan");
        let (h, cx) = open_with(&rig, cx);
        cx.simulate_input("/doc find rel");
        let popup = h
            .session
            .read_with(cx, |s, cx| s.input().read(cx).doc_popup(cx));
        let Some(DocPopup::Entries(rows)) = popup else {
            panic!("expected rows, got {popup:?}");
        };
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title, "Release notes");
        assert_eq!(rows[0].detail, "Release", "the title of its chat");
        assert_eq!(rows[0].run, "doc open Release notes");
        // Enter on the row opens that document, exactly named.
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(shown_title(&h, cx).as_deref(), Some("Release notes"));

        cx.simulate_input("/doc find zzz");
        let popup = h
            .session
            .read_with(cx, |s, cx| s.input().read(cx).doc_popup(cx));
        assert_eq!(popup, Some(DocPopup::Message("No document matches".into())));
        cx.simulate_keystrokes("ctrl-c");
        cx.simulate_input("/doc export ");
        let popup = h
            .session
            .read_with(cx, |s, cx| s.input().read(cx).doc_popup(cx));
        let Some(DocPopup::Entries(rows)) = popup else {
            panic!("expected formats");
        };
        let names: Vec<&str> = rows.iter().map(|row| row.title.as_str()).collect();
        assert_eq!(names, ["Markdown", "Web page", "PDF", "Copy"]);
    }

    #[gpui::test]
    fn the_plus_menu_has_a_document_row_that_types_doc(cx: &mut TestAppContext) {
        let (h, cx) = open_with(&Rig::new(), cx);
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let button = cx.debug_bounds("prompt-mode-button").expect("the + button");
        cx.simulate_click(button.center(), gpui::Modifiers::none());
        cx.run_until_parked();
        // Modes 0-2, then `@`, `/`, Document.
        let row = cx.debug_bounds("mode-menu-5").expect("the Document row");
        cx.simulate_click(row.center(), gpui::Modifiers::none());
        cx.run_until_parked();
        assert_eq!(prompt_of(&h, cx), "/doc ");
    }

    #[gpui::test]
    fn export_copy_puts_the_markdown_on_the_clipboard_and_other_commands_report(
        cx: &mut TestAppContext,
    ) {
        let rig = Rig::new();
        let (empty, cx) = open_with(&Rig::new(), cx);
        command(&empty, "doc export copy", cx);
        assert_eq!(notice(&empty, cx).as_deref(), Some("no document open"));
        command(&empty, "doc source", cx);
        assert_eq!(notice(&empty, cx).as_deref(), Some("no document open"));
        let doc = rig.doc("Plan");
        futures::executor::block_on(rig.service.save(doc.id, "# Plan\n")).unwrap();
        let (h, cx) = open_with(&rig, cx);
        command(&h, "doc open Plan", cx);
        command(&h, "doc export copy", cx);
        assert_eq!(
            cx.read_from_clipboard().and_then(|item| item.text()),
            Some("# Plan\n".to_owned())
        );
        command(&h, "doc export zip", cx);
        assert_eq!(
            notice(&h, cx).as_deref(),
            Some("usage: /doc export md|html|pdf|copy")
        );
        // The PDF asks for no path (a prompt would wait for the person): the
        // page is written to a temporary file and the notice follows. The
        // test platform cannot show that the browser opened.
        command(&h, "doc export pdf", cx);
        cx.run_until_parked();
        let mut waited = 0;
        while notice(&h, cx).as_deref()
            != Some("opened in the browser: use its print dialog to save the PDF")
            && waited < 100
        {
            cx.executor().allow_parking();
            std::thread::sleep(std::time::Duration::from_millis(20));
            cx.run_until_parked();
            waited += 1;
        }
        assert_eq!(
            notice(&h, cx).as_deref(),
            Some("opened in the browser: use its print dialog to save the PDF")
        );
        command(&h, "doc close", cx);
        assert_eq!(view(&h, cx), DocView::Hidden);
        command(&h, "doc only", cx);
        assert_eq!(view(&h, cx), DocView::Alone);
        command(&h, "doc split", cx);
        assert_eq!(view(&h, cx), DocView::Split);
    }

    #[gpui::test]
    fn deleting_a_chat_leaves_the_doc_files(cx: &mut TestAppContext) {
        let rig = Rig::new();
        let doc = rig.doc("Plan");
        futures::executor::block_on(rig.service.save(doc.id, "keep me")).unwrap();
        let (_h, _cx) = open_with(&rig, cx);
        // The store deletes the chat and, with it, the rows; the files stay.
        futures::executor::block_on(rig.service.store().delete(rig.session)).unwrap();
        assert!(
            futures::executor::block_on(rig.service.list())
                .unwrap()
                .is_empty()
        );
        let files = rig.files.files();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].2, "keep me");
    }
}

fn agent_block(id: BlockId, status: domain::block::AgentStatus) -> Block {
    Block {
        id,
        kind: BlockKind::Agent {
            agent_id: 1,
            name: "Find x".into(),
            kind: "explore".into(),
            origin: "user".into(),
            prompt: "Find x".into(),
            status,
            activity: Vec::new(),
            report: status.is_terminal().then(|| "Found x.".into()),
        },
    }
}

#[gpui::test]
fn an_agent_that_ends_wakes_the_idle_chat(cx: &mut TestAppContext) {
    use domain::block::AgentStatus;
    let (h, cx) = harness(vec![ScriptedResponse::text("It found x.")], cx);
    let id = BlockId::new();
    h.sink.emit(DomainEvent::BlockAdded {
        block: agent_block(id, AgentStatus::Running),
    });
    cx.run_until_parked();
    assert!(h.llm.requests().is_empty(), "a running agent wakes nothing");
    h.sink.emit(DomainEvent::BlockUpdated {
        block: agent_block(id, AgentStatus::Done),
    });
    wait_until(&h, cx, "the wake turn", |_, _| !h.llm.requests().is_empty());
    wait_until(&h, cx, "the end of the turn", |s, _| !s.is_busy());
    assert_eq!(h.llm.requests().len(), 1);
}

#[gpui::test]
fn an_agent_that_ends_during_a_turn_waits_for_it(cx: &mut TestAppContext) {
    use domain::block::AgentStatus;
    let (h, cx) = harness(
        vec![
            ScriptedResponse::text("first"),
            ScriptedResponse::text("woken"),
        ],
        cx,
    );
    h.session.update(cx, |s, cx| s.submit("hola".into(), cx));
    let id = BlockId::new();
    h.sink.emit(DomainEvent::BlockUpdated {
        block: agent_block(id, AgentStatus::Done),
    });
    wait_until(&h, cx, "both turns", |s, _| {
        !s.is_busy() && h.llm.requests().len() == 2
    });
}
